// SPDX-License-Identifier: GPL-2.0-or-later
//! Production binaries, using private Unix sockets in a temporary tree.
mod support;

use lumo_hub::library::Library;
use lumo_line::client::Client;
use lumo_line::page::{Choice, Order, Page, Value as Entry};
use serde_json::{Value, json};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::fd::OwnedFd;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use support::{Scratch, catalog};

const BIN: &str = env!("CARGO_BIN_EXE_lumo-hub");
const TIME: Duration = Duration::from_secs(5);

struct Process(Child);
impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn command(root: &Path) -> Command {
    let mut command = Command::new(BIN);
    command
        .args([
            format!("run={}", root.join("run").display()),
            format!("settings={}", root.join("data").display()),
            format!("catalog={}", catalog().display()),
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    command
}

fn until(mut done: impl FnMut() -> bool) {
    let end = Instant::now() + TIME;
    while !done() {
        assert!(
            Instant::now() < end,
            "timed out waiting for the local process"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn start(root: &Path) -> Process {
    let mut child = Process(command(root).spawn().unwrap());
    until(|| {
        assert!(child.0.try_wait().unwrap().is_none());
        Client::open(&root.join("run"), TIME).is_ok()
    });
    child
}

fn stop(mut child: Process) {
    // SAFETY: Only our own unreaped child has this pid.
    assert_eq!(unsafe { libc::kill(child.0.id() as i32, libc::SIGTERM) }, 0);
    until(|| {
        child
            .0
            .try_wait()
            .unwrap()
            .is_some_and(|status| status.success())
    });
}

fn menu(root: &Path, order: Order) -> Vec<String> {
    let mut client = Client::open(&root.join("run"), TIME).unwrap();
    let lines = client.ask(&order.line()).unwrap();
    assert!(
        lines.last().unwrap().starts_with(r#"{"done":"#),
        "{lines:?}"
    );
    lines
}

fn choose(root: &Path, row: &str, choice: Choice) {
    menu(
        root,
        Order::Choose {
            page: String::new(),
            row: row.into(),
            choice,
        },
    );
}

fn connected(root: &Path) -> usize {
    let lines = menu(root, Order::Page(String::new()));
    let page = Page::read(&lines, "").unwrap();
    let Entry::Fact(count) = &page.rows.iter().find(|r| r.id == "clients").unwrap().value else {
        panic!("No connection count")
    };
    count.parse().unwrap()
}

// The child reads and writes standard input and output. A socket pair lets a
// stalled test fail on a deadline, without binding a port or using the desktop.
struct Mcp {
    _child: Process,
    pipe: BufReader<UnixStream>,
    id: u64,
}

impl Mcp {
    fn new(root: Option<&Path>) -> Self {
        let (parent, child) = UnixStream::pair().unwrap();
        parent.set_read_timeout(Some(TIME)).unwrap();
        parent.set_write_timeout(Some(TIME)).unwrap();
        let arg = match root {
            None => format!("catalog={}", catalog().display()),
            Some(root) => format!("run={}", root.join("run").display()),
        };
        let child = Process(
            Command::new(BIN)
                .args(["mcp", &arg])
                .stdin(OwnedFd::from(child.try_clone().unwrap()))
                .stdout(OwnedFd::from(child))
                .spawn()
                .unwrap(),
        );
        let mut mcp = Self {
            _child: child,
            pipe: BufReader::new(parent),
            id: 0,
        };
        let init = mcp.call(
            "initialize",
            json!({"protocolVersion":"2025-06-18","capabilities":{},
            "clientInfo":{"name":"lab","version":"1"}}),
        );
        assert_eq!(init["serverInfo"]["name"], "lumo-hub");
        assert!(
            init["instructions"]
                .as_str()
                .unwrap()
                .contains("hub_status")
        );
        writeln!(
            mcp.pipe.get_mut(),
            "{}",
            json!({"jsonrpc":"2.0","method":"notifications/initialized"})
        )
        .unwrap();
        mcp
    }

    fn call(&mut self, method: &str, params: Value) -> Value {
        self.id += 1;
        let req = json!({"jsonrpc":"2.0","id":self.id,"method":method,"params":params});
        writeln!(self.pipe.get_mut(), "{req}").unwrap();
        let mut line = String::new();
        self.pipe.read_line(&mut line).unwrap();
        let response: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(response["id"], self.id);
        assert!(response.get("error").is_none(), "{response}");
        response["result"].clone()
    }

    fn tool(&mut self, name: &str, args: Value) -> Value {
        let result = self.call("tools/call", json!({"name":name,"arguments":args}));
        let parsed: Value =
            serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(result["structuredContent"], parsed);
        assert_eq!(result["isError"], parsed.get("error").is_some());
        parsed
    }

    fn plan(&mut self, pins: Value) -> Value {
        let data = self.tool("plan_favorites", json!({"favorites":pins}));
        assert_eq!(data["after"], pins);
        assert_eq!(data["expires_in_seconds"], 600);
        assert!(data["plan"].is_string());
        data["plan"].clone()
    }

    fn apply(&mut self, plan: &Value, confirm: bool) -> Value {
        self.tool("apply_favorites", json!({"plan":plan,"confirm":confirm}))
    }
}

#[test]
fn sample_mcp_inspects_and_plays_data_without_installing_anything() {
    let mut mcp = Mcp::new(None);
    let tools = mcp.call("tools/list", json!({}))["tools"].clone();
    let tools = tools.as_array().unwrap();
    assert_eq!(tools.len(), 4);
    for tool in tools {
        assert_eq!(tool["annotations"]["readOnlyHint"], true);
        assert_eq!(tool["annotations"]["openWorldHint"], false);
        assert_eq!(tool["inputSchema"]["additionalProperties"], false);
    }
    let status = mcp.tool("hub_status", json!({}));
    assert_eq!(status["scope"], "sample");
    assert_eq!(status["can_edit_favorites"], false);
    assert_eq!(status["layout"], "watch");
    assert_eq!(status["source"], "lumohub");
    assert_eq!(status["source_name"], "Lumo Hub");
    assert!(status.get("retained").is_none());
    assert_eq!(status["defaults"], json!(["tv.player", "store", "inputs"]));
    let list = mcp.tool("hub_catalog", json!({}));
    let packages = list["apps"].as_array().unwrap();
    assert_eq!(packages.len(), 3);
    for package in packages {
        assert_eq!(package["available_publisher"], "Lumo TV");
        assert_eq!(package["available_title"], package["title"]);
        assert_eq!(package["available_bytes"], package["bytes"]);
        assert!(package["installed_publisher"].is_null());
        assert_eq!(package["permissions"], json!([]));
    }
    let app = mcp.tool("hub_app", json!({"id":"scoreboard"}));
    assert_eq!(app["publisher"], "Lumo TV");
    assert_eq!(app["permissions"], json!([]));
    assert_eq!(app["title"], "Scoreboard");
    let preview = mcp.tool(
        "hub_preview",
        json!({"id":"scoreboard","choices":[1,1,2,3,2,1]}),
    );
    assert_eq!(preview["publisher"], "Lumo TV");
    assert!(preview["heading"].as_str().unwrap().contains("1   :   1"));
    let quiz = mcp.tool(
        "hub_preview",
        json!({"id":"quickcount","choices":[2,1,3,2,1]}),
    );
    assert_eq!(quiz["heading"], "5 out of 5");
    assert_eq!(
        mcp.tool("hub_preview", json!({"id":"quickcount","choices":[4]}))["error"],
        "unknown_choice"
    );
    assert_eq!(
        mcp.tool("hub_app", json!({"id":"missing"}))["error"],
        "unknown_app"
    );
    assert_eq!(
        mcp.tool("plan_favorites", json!({"favorites":[]}))["error"],
        "read_only"
    );
    assert_eq!(
        mcp.tool("install", json!({"id":"scoreboard"}))["error"],
        "unknown_tool"
    );
    assert_eq!(mcp.tool("hub_status", json!({})), status);
}

#[test]
fn live_access_needs_the_switch_a_fresh_plan_and_an_explicit_confirmation() {
    let root = Scratch::new("mcp");
    let root = root.0.as_path();
    let hub = start(root);
    let mut mcp = Mcp::new(Some(root));
    assert_eq!(mcp.tool("hub_status", json!({}))["scope"], "local");
    assert_eq!(connected(root), 1);
    assert_eq!(
        mcp.tool("plan_favorites", json!({"favorites":[]}))["error"],
        "read_only"
    );
    choose(root, "assistant", Choice::Switch(true));
    let tools = mcp.call("tools/list", json!({}));
    assert_eq!(tools["tools"].as_array().unwrap().len(), 6);
    assert_eq!(tools["tools"][5]["annotations"]["readOnlyHint"], false);
    for pins in [
        json!(["store", "store"]),
        json!(["app.scoreboard"]),
        json!(["hdmi6"]),
        json!([0]),
    ] {
        assert!(mcp.tool("plan_favorites", json!({"favorites":pins}))["error"].is_string());
    }
    let stale = mcp.plan(json!(["inputs"]));
    choose(root, "assistant", Choice::Switch(false));
    choose(root, "assistant", Choice::Switch(true));
    assert_eq!(mcp.apply(&stale, true)["error"], "changed");
    let pins = json!(["inputs", "store", "tv.player"]);
    let plan = mcp.plan(pins.clone());
    assert_eq!(mcp.apply(&plan, false)["error"], "confirmation_required");
    assert!(mcp.tool("hub_status", json!({}))["favorites"].is_null());
    let result = mcp.apply(&plan, true);
    assert_eq!(result["verified"], true);
    assert_eq!(result["undo"], json!({"favorites":null}));
    assert_eq!(mcp.apply(&plan, true)["error"], "no_plan");
    assert_eq!(mcp.tool("hub_status", json!({}))["favorites"], pins);
    let draft = mcp.plan(Value::Null);
    choose(root, "disconnect", Choice::Action);
    assert_eq!(connected(root), 0);
    assert_eq!(mcp.apply(&draft, true)["error"], "disconnected");
    stop(hub);
    assert!(!root.join("run/socket").exists());
    let restarted = start(root);
    assert_eq!(mcp.tool("hub_status", json!({}))["error"], "disconnected");
    let mut new = Mcp::new(Some(root));
    assert_eq!(new.tool("hub_status", json!({}))["favorites"], pins);
    let plan = new.plan(Value::Null);
    assert_eq!(new.apply(&plan, true)["verified"], true);
    choose(root, "assistant", Choice::Switch(false));
    assert_eq!(
        Library::load(&root.join("data")).unwrap(),
        Library::default()
    );
    assert!(fs::read_dir(root.join("data")).unwrap().next().is_none());
    stop(restarted);
}

/// The base asks this every half minute and ends a program that stays silent, see
/// `base/src/parts/hearing.rs`.
#[test]
fn a_question_that_hub_does_not_know_gets_an_answer() {
    let scratch = Scratch::new("alive");
    let child = start(&scratch.0);
    let mut stream = UnixStream::connect(scratch.0.join("run/socket")).unwrap();
    stream.set_read_timeout(Some(TIME)).unwrap();
    stream.write_all(b"{\"order\":\"alive\"}\n").unwrap();
    let mut answer = String::new();
    BufReader::new(stream).read_line(&mut answer).unwrap();
    assert_eq!(answer, "{\"failed\":\"unknown\"}\n");
    assert_eq!(connected(&scratch.0), 0);
    stop(child);
}

#[test]
fn only_one_owner_with_private_folders_and_no_dangling_socket() {
    let folder = Scratch::new("one");
    let root = folder.0.as_path();
    let hub = start(root);
    for (entry, mode) in [("run", 0o700), ("data", 0o700), ("run/socket", 0o600)] {
        assert_eq!(
            root.join(entry).metadata().unwrap().permissions().mode() & 0o777,
            mode
        );
    }
    assert!(!command(root).status().unwrap().success());
    choose(root, "assistant", Choice::Switch(true));
    assert_eq!(
        root.join("data/library.json")
            .metadata()
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
    fs::write(root.join("data/other"), b"untouched").unwrap();
    stop(hub);
    assert!(fs::read_dir(root.join("run")).unwrap().next().is_none());
    assert_eq!(fs::read(root.join("data/other")).unwrap(), b"untouched");
    fs::rename(root.join("data"), root.join("kept")).unwrap();
    symlink(root.join("kept"), root.join("data")).unwrap();
    assert!(!command(root).status().unwrap().success());
    assert_eq!(fs::read(root.join("kept/other")).unwrap(), b"untouched");
}
