// SPDX-License-Identifier: GPL-2.0-or-later
use super::*;

#[test]
fn a_sample_can_only_read_the_same_library() {
    let mut sample = Target::sample();
    let catalog = sample.tools();
    assert_eq!(catalog.len(), 5);
    for entry in catalog {
        assert_eq!(entry["annotations"]["readOnlyHint"], true);
        assert_eq!(entry["inputSchema"]["additionalProperties"], false);
    }
    let status = sample.call("player_status", &json!({}));
    assert_eq!(status["source"], "sample");
    assert_eq!(status["can_control"], false);
    let home = sample.call("player_home", &json!({}));
    assert_eq!(
        home["continue_watching"]["items"][0]["resume_ms"],
        2_580_000
    );
    let added = &home["recently_added"]["items"];
    assert_eq!(added[0]["name"], "Paper Planets");
    let id = &home["folders"]["items"][0]["id"];
    let list = sample.call("player_list", &json!({"id":id,"offset":80,"limit":2}));
    assert_eq!(list["items"].as_array().unwrap().len(), 2);
    assert_eq!(list["next_offset"], 82);
    let found = sample.call("player_search", &json!({"query":"Blue Hour"}));
    let title = sample.call("player_title", &json!({"id":found["items"][0]["id"]}));
    assert_eq!(title["item"]["name"], "Blue Hour");
    assert_eq!(title["tracks"].as_array().unwrap().len(), 5);
    assert_eq!(title["tracks"][4]["drawn_by_server"], true);
    for value in [status, home, list, found, title] {
        let line = value.to_string();
        for private in [
            crate::sample::ADDRESS,
            crate::sample::USER,
            crate::sample::CODE,
            crate::sample::SERVER,
        ] {
            assert!(!line.contains(private));
        }
    }
}

#[test]
fn player_list_accepts_letters_only_for_artists_and_albums() {
    let id = "0123456789abcdef0123456789abcdef";
    for part in ["artists", "albums"] {
        let letters = ('a'..='z')
            .map(String::from)
            .chain(["signs".into(), "other".into()]);
        for letter in letters {
            let page = format!("{id}-{part}-in-{letter}");
            let args = json!({"id":page});
            assert_eq!(inspect::list(&args), Some(page.as_str()));
            assert!(inspect::identifier(&args).is_none());
            assert!(inspect::playable(&args).is_none());
        }
    }
    for suffix in [
        "-in-a",
        "-songs-in-a",
        "-artists-in-A",
        "-albums-in-aa",
        "-albums-in-",
        "-artists-in-other-in-b",
        "-albums-in-a-songs",
        "-albums-in-0",
    ] {
        assert!(inspect::list(&json!({"id":format!("{id}{suffix}")})).is_none());
    }
    for entry in [id.to_ascii_uppercase(), id[1..].to_owned()] {
        assert!(inspect::list(&json!({"id":format!("{entry}-albums-in-a")})).is_none());
    }
}

#[test]
fn bad_arguments_do_not_reach_a_server() {
    let mut target = Target::sample();
    for (name, args) in [
        ("player_home", json!({"limit":21})),
        ("player_search", json!({"query":"\n"})),
        ("player_list", json!({"id":"../"})),
        ("player_list", json!({"id":"pm-recent","video_info":true})),
        (
            "player_list",
            json!({"id":"pm-short","video_info":true,"limit":2}),
        ),
        ("player_list", json!({"id":"pm-short","video_info":"false"})),
        ("player_home", json!({"offset":-1})),
        (
            "player_title",
            json!({"id":"0".repeat(32),"url":"elsewhere"}),
        ),
        ("player_status", json!({"target":1})),
        ("player_status", json!(null)),
    ] {
        assert_eq!(target.call(name, &args)["error"], "invalid_arguments");
    }
    for name in ["player_plan", "player_apply", "sign_out"] {
        assert_eq!(target.call(name, &json!({}))["error"], "unknown_tool");
    }
}

#[test]
fn the_wire_is_bounded_and_notifications_have_no_answer() {
    let input = concat!(
        "{\n",
        "{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n",
        "{\"jsonrpc\":\"2.0\",\"method\":\"initialize\",\"id\":1}\n",
        "{\"jsonrpc\":\"2.0\",\"method\":\"tools/call\",\"id\":2,\"params\":{\"name\":\"player_status\"}}\n"
    );
    let mut out = vec![];
    serve(Target::sample(), input.as_bytes(), &mut out).unwrap();
    let result: Vec<Value> = std::str::from_utf8(&out)
        .unwrap()
        .lines()
        .map(|s| serde_json::from_str(s).unwrap())
        .collect();
    assert_eq!(result.len(), 3);
    assert_eq!(result[0]["error"]["code"], -32700);
    assert_eq!(result[1]["result"]["serverInfo"]["name"], "lumo-player");
    assert_eq!(result[2]["result"]["structuredContent"]["offline"], true);
    assert!(
        serve(
            Target::sample(),
            vec![b'a'; MAX as usize].as_slice(),
            io::sink()
        )
        .is_err()
    );
}
