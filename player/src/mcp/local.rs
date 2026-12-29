// SPDX-License-Identifier: GPL-2.0-or-later
//! The stdio bridge never reconnects after losing a named visit.
use super::*;
use lumo_line::client::Client;
use std::path::Path;

pub struct Connection {
    client: Client,
    control: bool,
}

fn call(client: &mut Client, name: &str, args: &Value) -> Value {
    let line = json!({"order":"assistant","operation":name,"args":args}).to_string();
    if line.len() > 4000 {
        return error("invalid_arguments");
    }
    client
        .ask(&line)
        .ok()
        .and_then(|lines| {
            if lines.len() != 2 {
                return None;
            }
            let result = serde_json::from_str::<Value>(&lines[0]).ok()?;
            result.get("result").cloned()
        })
        .unwrap_or_else(|| error("disconnected"))
}

impl Connection {
    pub fn open(folder: &Path) -> io::Result<Self> {
        let mut client = Client::open(folder, Duration::from_secs(15))?;
        let hello = call(&mut client, "attach", &json!({}));
        if hello["can_read"] != true {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "Open Player and enable Assistant Access for this visit.",
            ));
        }
        Ok(Self {
            client,
            control: hello["can_control"] == true,
        })
    }

    pub(super) fn tools(&self, list: &mut Vec<Value>) {
        if !self.control {
            return;
        }
        list.push(tool("player_plan",
            "Preview a playback change. Start only the title open on the TV, or a song or chapter in the list open there. Resume is for a film or the chapter that player_status offers. For other actions use the current ID. Next and previous are for songs and chapters. Seek in milliseconds, or choose a track number from player_title.",
            json!({
                "action":{"type":"string","enum":["start","resume","pause","play","next","previous","seek","stop","sound","subtitles","subtitles_off"]},
                "id":{"type":"string","pattern":"^([a-f0-9]{32}(-[0-9]{1,12})?|st-[a-z0-9-]{1,72})$"},
                "position_ms":{"type":"integer","minimum":0},
                "track":{"type":"integer","minimum":0,"maximum":4294967295_u64},
            }),&["id","action"],true));
        list.push(tool("player_apply",
            "Apply one reviewed plan with the owner's explicit confirmation. Check the reported state before any other change.",
            json!({"plan":{"type":"string","maxLength":80},"confirm":{"type":"boolean","const":true}}),
            &["plan","confirm"],false));
    }

    pub(super) fn call(&mut self, name: &str, args: &Value) -> Value {
        if !(matches!(
            name,
            "player_status" | "player_home" | "player_list" | "player_search" | "player_title"
        ) || self.control && matches!(name, "player_plan" | "player_apply"))
        {
            return error("unknown_tool");
        }
        call(&mut self.client, name, args)
    }
}
