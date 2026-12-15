use super::*;
use crate::ModelStore;
use gcode_coding_agent::group::{Discussion, Speaker};

pub(super) fn contains(row: &Value, id: &str) -> bool {
    row["memberIDs"]
        .as_array()
        .is_some_and(|ids| ids.iter().any(|v| v == id))
}

fn members<'a>(group: &Value, list: &'a [Value]) -> Result<Vec<&'a Value>> {
    let ids = group["memberIDs"]
        .as_array()
        .filter(|v| (2..=10).contains(&v.len()))
        .ok_or_else(|| Error::other("A group needs 2–10 Bots"))?;
    let mut seen = std::collections::HashSet::new();
    ids.iter()
        .map(|id| {
            let item = list
                .iter()
                .find(|v| v["id"] == *id && v["memberIDs"].is_null() && v["enabled"] == true)
                .ok_or_else(missing)?;
            let name = field(item, "name")?.trim();
            if name.contains(['@', '\n', '\r'])
                || matches!(name, "所有人" | "全体成员")
                || name.eq_ignore_ascii_case("everyone")
                || !seen.insert(name.to_lowercase())
            {
                return Err(Error::other("Group members need distinct names without @"));
            }
            Ok(item)
        })
        .collect()
}

pub(super) fn validate_membership(list: &[Value], id: &str) -> Result<()> {
    for group in list.iter().filter(|v| contains(v, id)) {
        members(group, list)?;
    }
    Ok(())
}

pub(super) fn configure(
    bot: &mut Value,
    body: &Value,
    list: &[Value],
    creating: bool,
) -> Result<()> {
    if let Some(ids) = body.get("memberIDs") {
        if !creating && !bot["memberIDs"].is_array() {
            return Err(Error::other("Cannot convert a private chat to a group"));
        }
        if !ids.is_array() {
            return Err(Error::other("Invalid group members"));
        }
        bot["memberIDs"] = ids.clone();
    }
    if bot["memberIDs"].is_null() {
        return Ok(());
    }
    let lead = members(bot, list)?[0];
    for key in ["providerID", "modelID", "variant"] {
        bot[key] = lead[key].clone();
    }
    if let Some(value) = body.get("mentionOnly") {
        if !value.is_boolean() {
            return Err(Error::other("Invalid reply policy"));
        }
        bot["mentionOnly"] = value.clone();
    }
    Ok(())
}

pub(super) fn select<'a>(bot: &Value, list: &'a [Value], text: &str) -> Result<Vec<&'a Value>> {
    let roster = members(bot, list)?;
    let mut selected = vec![];
    let mut mentioned = false;
    for (start, _) in text.match_indices('@') {
        if text[..start]
            .chars()
            .next_back()
            .is_some_and(|c| c.is_ascii_alphanumeric())
        {
            continue;
        }
        mentioned = true;
        let tail = &text[start + 1..];
        let matches = |name: &str| {
            tail.strip_prefix(name)
                .is_some_and(|s| s.chars().next().is_none_or(|c| !c.is_alphanumeric()))
        };
        if ["Everyone", "everyone", "所有人", "全体成员"]
            .into_iter()
            .any(matches)
        {
            return Ok(roster);
        }
        if let Some(member) = roster
            .iter()
            .filter(|v| matches(v["name"].as_str().unwrap().trim()))
            .max_by_key(|v| v["name"].as_str().unwrap().len())
        {
            if !selected.contains(member) {
                selected.push(*member);
            }
        }
    }
    if selected.is_empty() {
        if bot["mentionOnly"] == true || mentioned {
            return Err(Error::other("@ a group member or @Everyone"));
        }
        return Ok(roster);
    }
    Ok(selected)
}

impl Contacts {
    pub(crate) fn organizer_model(
        &self,
        session: &Session,
    ) -> Result<Option<(String, String, Option<String>)>> {
        let Some(identity) = identity(session) else {
            return Ok(None);
        };
        let registry = lock(&self.data)?;
        let list = bots(&registry)?;
        let Some(bot) = list
            .iter()
            .find(|v| v["id"] == identity["id"] && v["memberIDs"].is_array())
        else {
            return Ok(None);
        };
        let lead = members(bot, list)?[0];
        Ok(Some((
            field(lead, "providerID")?.to_owned(),
            field(lead, "modelID")?.to_owned(),
            lead["variant"].as_str().map(str::to_owned),
        )))
    }

    pub(crate) fn discussion(
        &self,
        session: &Session,
        parts: &Value,
        models: &ModelStore,
    ) -> Result<Option<Discussion>> {
        let Some(identity) = identity(session) else {
            return Ok(None);
        };
        let registry = lock(&self.data)?;
        let list = bots(&registry)?;
        let bot = list
            .iter()
            .find(|v| v["id"] == identity["id"] && v["sessionID"] == session.header().id)
            .ok_or_else(missing)?;
        if bot["memberIDs"].is_null() {
            return Ok(None);
        }
        // Expanded attachment text cannot authorize additional recipients.
        let text = parts
            .as_array()
            .ok_or_else(missing)?
            .iter()
            .filter(|part| part["type"] == "text")
            .filter_map(|part| part["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n");
        let roster = members(bot, list)?;
        let lead = roster[0];
        let selected = select(bot, list, &text)?;
        let mut speakers = vec![];
        for v in &selected {
            if v["id"] == lead["id"] {
                continue;
            }
            let (client, model) = models
                .resolve(field(v, "providerID")?, field(v, "modelID")?)
                .map_err(Error::other)?;
            speakers.push(Speaker {
                id: field(v, "id")?.to_owned(),
                name: field(v, "name")?.to_owned(),
                role: v["defaultPrompt"].as_str().unwrap_or_default().to_owned(),
                client: client
                    .with_image_input(model.metadata.input_types.iter().any(|v| v == "image")),
                model: model.id,
                effort: v["variant"].as_str().map(str::to_owned),
                pricing: model.metadata.pricing,
                max_output: model.metadata.max_output.try_into().map_err(Error::other)?,
            });
        }
        Ok(Some(Discussion {
            speakers,
            lead_id: field(lead, "id")?.to_owned(),
            lead: selected
                .contains(&lead)
                .then(|| lead["name"].as_str().unwrap().to_owned()),
            role: lead["defaultPrompt"]
                .as_str()
                .unwrap_or_default()
                .to_owned(),
            topic: bot["defaultPrompt"].as_str().unwrap_or_default().to_owned(),
            roster: roster
                .iter()
                .map(|v| v["name"].as_str().unwrap())
                .collect::<Vec<_>>()
                .join("、"),
        }))
    }
}
