// SPDX-License-Identifier: GPL-2.0-or-later
//! The tools of an assistant that only look at the TV.
//!
//! The base describes itself in full, see `report` in `lumo_base::tv`. A short answer is
//! easier to read, so these functions choose what is asked for.
use super::{Base, Caller, Failure, MUTE, Outcome, POWER_MODE, VOLUME, ask, power, text};
use crate::inputs;
use crate::state::State;
use serde_json::{Value, json};

/// The name of the first page of the menu, and what stands between two pages.
const FIRST_PAGE: &str = "Menu";
const BELOW: &str = " > ";
/// An answer with more settings than that is of no help. No page has as many.
const MOST_FOUND: usize = 25;

pub fn status(base: Base, caller: &Caller, _: &Value) -> Outcome {
    let (state, screen) = (State::ask(base)?, ask(base, "screen")?);
    let input = |input: &Value| {
        let id = input["id"].as_str()?;
        let name = inputs::name(&state, id)?;
        Some(json!({"id": id, "name": name, "connected": input["connected"]}))
    };
    let mut status = json!({
        "name": state.name(),
        "power": power(&screen),
        "input": screen["input"]["id"],
        "input_name": screen["input"]["name"],
        "picture": screen["input"]["picture"],
        "sound_format": screen["input"]["sound"],
        "inputs": state.inputs().filter_map(input).collect::<Vec<_>>(),
        "sound": sound(&state),
        "may_change": caller.may_change,
    });
    for (name, path) in [
        ("picture_mode", "picture/picture_mode"),
        ("audio_mode", "audio/equalizer/audio_mode"),
        ("sleep_timer", "timers/sleep_timer"),
        ("power_mode", POWER_MODE),
    ] {
        status[name] = state.word(path).into();
    }
    Ok(status)
}

/// How loud the TV is, and why that has no effect if it has none.
pub fn sound(state: &State) -> Value {
    let volume = state.setting(VOLUME).unwrap_or(&Value::Null);
    let muted = state.word(MUTE) == Some("On");
    let mut sound = json!({"volume": volume["value"], "muted": muted});
    if let Some(obstacle) = volume.get("obstacle") {
        sound["obstacle"] = obstacle.clone();
    }
    sound
}

/// All settings of the menu. The pages that lead to each one become one text.
pub fn all_settings(base: Base) -> Result<Vec<Value>, Failure> {
    let mut settings = ask(base, "settings")?;
    let settings = settings.as_array_mut().map(std::mem::take);
    let name_page = |mut setting: Value| {
        let pages = setting["pages"].as_array().into_iter().flatten();
        let pages: Vec<_> = pages.filter_map(Value::as_str).collect();
        let page = match pages.is_empty() {
            true => FIRST_PAGE.into(),
            false => pages.join(BELOW),
        };
        if let Some(fields) = setting.as_object_mut() {
            fields.remove("pages");
            fields.insert("page".into(), page.into());
        }
        setting
    };
    let settings = settings.unwrap_or_default().into_iter();
    Ok(settings.map(name_page).collect())
}

pub fn settings(base: Base, _: &Caller, arguments: &Value) -> Outcome {
    let all = all_settings(base)?;
    // Each page with the number of its settings, in the order of the menu.
    let mut pages: Vec<(&str, usize)> = Vec::new();
    for setting in &all {
        let page = text(setting, "page");
        match pages.iter_mut().find(|(known, _)| *known == page) {
            Some((_, count)) => *count += 1,
            None => pages.push((page, 1)),
        }
    }
    let list = |pages: Vec<(&str, usize)>| -> Value {
        let page = |(page, count)| json!({"page": page, "settings": count});
        pages.into_iter().map(page).collect()
    };
    let page = text(arguments, "page").trim();
    let words = text(arguments, "search").to_lowercase();
    let words: Vec<_> = words.split_whitespace().collect();
    if page.is_empty() && words.is_empty() {
        return Ok(json!({"pages": list(pages)}));
    }
    let is_on_page =
        |setting: &&Value| page.is_empty() || text(setting, "page").eq_ignore_ascii_case(page);
    let has_words = |setting: &&Value| {
        let about = ["title", "path", "help", "page"].map(|name| text(setting, name));
        let about = about.join(" ").to_lowercase();
        words.iter().all(|word| about.contains(word))
    };
    let found = all.iter().filter(is_on_page).filter(has_words);
    let found: Vec<_> = found.collect();
    // A page can lead to others and have no setting of its own.
    let below = format!("{page}{BELOW}").to_lowercase();
    if words.is_empty() {
        pages.retain(|(known, _)| known.to_lowercase().starts_with(&below));
    } else {
        pages.clear();
    }
    if found.is_empty() && pages.is_empty() {
        let text = "Nothing is like that. Without arguments this tool lists all pages.";
        return Err(Failure::new("not_found", text));
    }
    let shown = &found[..found.len().min(MOST_FOUND)];
    let mut answer = json!({"settings": shown});
    if found.len() > MOST_FOUND {
        answer["more"] = (found.len() - MOST_FOUND).into();
    }
    if !pages.is_empty() {
        answer["pages"] = list(pages);
    }
    Ok(answer)
}

pub fn screen(base: Base, _: &Caller, _: &Value) -> Outcome {
    ask(base, "screen")
}
