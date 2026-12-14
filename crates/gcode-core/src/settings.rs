use super::{lock, now, Application};
use gcode_agent::Delivery;
use serde_json::{json, Map, Value};
use std::{
    collections::HashSet,
    fs::{self, File},
    io::{Error, ErrorKind, Read, Result, Write},
    path::Path,
    sync::Mutex,
};

pub mod project_icons;
mod workspaces;

type Settings = Map<String, Value>;
pub(super) static WRITES: Mutex<()> = Mutex::new(());
const LIMIT: u64 = 8 * 1024 * 1024;
const FIELDS: &[&str] = &[
    "activeProjectId",
    "activityRenderMode",
    "autoCreateWorktree",
    "chatRenderMode",
    "collapsedModelProviders",
    "collapsibleThinkingBlocks",
    "cornerRadius",
    "darkThemeId",
    "defaultFileViewerPreview",
    "defaultGitIdentityId",
    "defaultModel",
    "defaultVariant",
    "desktopKeepAwakeEnabled",
    "desktopLanAccessEnabled",
    "desktopMinimizeToTrayEnabled",
    "desktopWindowControlsPosition",
    "dictationEnabled",
    "diffLayoutPreference",
    "directoryShowHidden",
    "draftStarters",
    "favoriteModels",
    "filesViewShowGitignored",
    "followUpBehavior",
    "fontSize",
    "gitChangesViewMode",
    "gitModelId",
    "gitProviderId",
    "gitmojiEnabled",
    "globalBehaviorPrompt",
    "hiddenModels",
    "homeDirectory",
    "hubProjectLayout",
    "inputBarOffset",
    "inputSpellcheckEnabled",
    "lastDirectory",
    "lightThemeId",
    "markdownDisplayMode",
    "maxLastMessageLength",
    "messageLimit",
    "messageStreamTransport",
    "mobileKeyboardMode",
    "monoFont",
    "nativeNotificationsEnabled",
    "notificationMode",
    "notificationTemplates",
    "notifyOnAssistants",
    "notifyOnCompletion",
    "notifyOnError",
    "notifyOnGoals",
    "notifyOnQuestion",
    "notifyOnScheduledTasks",
    "notifyOnSubtasks",
    "openInAppId",
    "padding",
    "pinnedDirectories",
    "projectOrderActivity",
    "projectSortOrder",
    "projects",
    "promptNavigatorEnabled",
    "providerOrder",
    "recentAgents",
    "recentEfforts",
    "recentModels",
    "recentSearches",
    "reportUsage",
    "responseStyleCustomInstructions",
    "responseStyleEnabled",
    "responseStylePreset",
    "sessionGoalEnabled",
    "sessionTitleRefreshEnabled",
    "shortcutOverrides",
    "showAssistantTps",
    "showDeletionDialog",
    "showExpandedBashTools",
    "showReasoningTraces",
    "showSplitAssistantMessageActions",
    "showSubagentTaskDetails",
    "showTextJustificationActivity",
    "showToolFileIcons",
    "showTurnChangedFiles",
    "sidebarView",
    "skillCatalogs",
    "smallModelOverride",
    "smallModelUseDefault",
    "splashBgDark",
    "splashBgLight",
    "splashFgDark",
    "splashFgLight",
    "stickyUserHeader",
    "sttLanguage",
    "sttLocalModel",
    "sttModel",
    "sttProvider",
    "sttServerUrl",
    "summarizeLastMessage",
    "summaryCommitPrompt",
    "summaryCustomBaseURL",
    "summaryCustomModelID",
    "summaryLength",
    "summaryModelID",
    "summaryModelMode",
    "summaryProviderID",
    "summarySessionTitlePrompt",
    "summaryThreshold",
    "terminalFontSize",
    "themeVariant",
    "timeFormatPreference",
    "toolCallExpansion",
    "typographySizes",
    "uiFont",
    "uiLanguage",
    "useSystemTheme",
    "userMessageRenderingMode",
    "weekStartPreference",
];

fn invalid() -> Error {
    Error::new(ErrorKind::InvalidInput, "invalid application settings")
}

fn projects(value: &Value) -> Result<Value> {
    let mut ids = HashSet::new();
    let mut rows = Vec::new();
    for item in value.as_array().ok_or_else(invalid)? {
        let mut row = item.as_object().ok_or_else(invalid)?.clone();
        row.retain(|key, _| {
            matches!(
                key.as_str(),
                "id" | "path"
                    | "paths"
                    | "hostId"
                    | "label"
                    | "icon"
                    | "iconImage"
                    | "iconBackground"
                    | "color"
                    | "defaultModel"
                    | "addedAt"
                    | "lastOpenedAt"
                    | "sidebarCollapsed"
            )
        });
        for key in ["id", "path"] {
            let value = row
                .get(key)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(invalid)?
                .to_owned();
            if key == "id" && !ids.insert(value.clone()) {
                return Err(invalid());
            }
            row.insert(key.into(), Value::String(value));
        }
        if let Some(paths) = row.get("paths") {
            if paths
                .as_array()
                .ok_or_else(invalid)?
                .iter()
                .any(|s| s.as_str().is_none_or(|s| s.trim().is_empty()))
            {
                return Err(invalid());
            }
        }
        rows.push(Value::Object(row));
    }
    Ok(Value::Array(rows))
}

fn order(layout: &Value) -> Result<Vec<String>> {
    let mut seen = HashSet::new();
    let mut ids = vec![];
    if let Some(input) = layout.get("order") {
        for id in input.as_array().ok_or_else(invalid)? {
            let id = id
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(invalid)?;
            if seen.insert(id) {
                ids.push(id.to_owned());
            }
        }
    }
    Ok(ids)
}

fn update_layout(data: &mut Settings, input: &Value) -> Result<()> {
    let hub = input["hubId"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(invalid)?;
    let current = data.get("hubProjectLayout").unwrap_or(&Value::Null);
    let same = current["hubId"] == hub;
    let mut ids = order(input)?;
    let mut collapsed = Settings::new();
    if same {
        if let Some(old) = current["collapsed"].as_object() {
            collapsed.clone_from(old);
        }
    }
    if let Some(patch) = input.get("collapsed") {
        for (id, value) in patch.as_object().ok_or_else(invalid)? {
            if id.trim().is_empty() || !value.is_boolean() {
                return Err(invalid());
            }
            collapsed.insert(id.clone(), value.clone());
        }
    }
    if same && ids.is_empty() {
        ids = order(current)?;
    } else {
        data.insert(
            "projectOrderActivity".into(),
            json!({"since":now(),"byId":{}}),
        );
    }
    data.insert(
        "hubProjectLayout".into(),
        json!({"hubId":hub,"order":ids,"collapsed":collapsed}),
    );
    Ok(())
}

fn promote(data: &mut Settings, input: &Value) -> Result<()> {
    let activity = input["activity"].as_object().ok_or_else(invalid)?;
    if data
        .get("projectSortOrder")
        .is_some_and(|v| v != "manual" && v != "recent")
    {
        return Ok(());
    }
    let current = data.get("projectOrderActivity").unwrap_or(&Value::Null);
    let since = current["since"].as_i64().unwrap_or(0);
    let mut rank = current["byId"].as_object().cloned().unwrap_or_default();
    let layout = data.get_mut("hubProjectLayout").ok_or_else(invalid)?;
    let mut ids = order(layout)?;
    let mut known: HashSet<_> = ids.iter().cloned().collect();
    let time = now();
    for (id, stamp) in activity {
        if id.trim().is_empty() {
            return Err(invalid());
        }
        let stamp = stamp.as_i64().ok_or_else(invalid)?.min(time);
        if stamp <= rank.get(id).and_then(Value::as_i64).unwrap_or(since) {
            continue;
        }
        if known.insert(id.clone()) {
            ids.push(id.clone());
        }
        rank.insert(id.clone(), json!(stamp));
    }
    ids.sort_by_key(|id| std::cmp::Reverse(rank.get(id).and_then(Value::as_i64).unwrap_or(0)));
    layout
        .as_object_mut()
        .ok_or_else(invalid)?
        .insert("order".into(), json!(ids));
    data.insert(
        "projectOrderActivity".into(),
        json!({"since":since,"byId":rank}),
    );
    Ok(())
}

pub(super) fn read(path: &Path) -> Result<Settings> {
    if fs::symlink_metadata(path).is_ok_and(|m| !m.is_file()) {
        return Err(invalid());
    }
    let file = match File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Settings::new()),
        Err(e) => return Err(e),
    };
    if !file.metadata()?.is_file() {
        return Err(invalid());
    }
    let mut bytes = Vec::new();
    file.take(LIMIT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > LIMIT {
        return Err(invalid());
    }
    serde_json::from_slice(&bytes)
        .map_err(|_| Error::new(ErrorKind::InvalidData, "invalid settings file"))
}

pub(super) fn write(path: &Path, settings: &Settings) -> Result<()> {
    let bytes = serde_json::to_vec_pretty(settings)?;
    if bytes.len() as u64 > LIMIT {
        return Err(invalid());
    }
    let tmp = path.with_extension(format!("{}-{}.tmp", std::process::id(), now()));
    let mut options = File::options();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&tmp)?;
    let result = file.write_all(&bytes).and_then(|_| file.sync_all());
    drop(file);
    if let Err(e) = result.and_then(|_| fs::rename(&tmp, path)) {
        let _ = fs::remove_file(tmp);
        return Err(e);
    }
    Ok(())
}

fn style_preset(name: &str) -> Option<&'static str> {
    Some(match name {
        "concise" => "Be concise. Lead with the answer and include only essential details.",
        "detailed" => "Explain the answer in detail, including relevant reasoning, trade-offs, and examples.",
        "mentor" => "Act as a mentor. Explain why each important step works and help me apply it independently.",
        "pushback" => "Challenge unsupported assumptions, explain risks, and suggest better alternatives when warranted.",
        "noFiller" => "Skip pleasantries, filler, and repetition. Give the answer directly.",
        "matchEnergy" => "Match my tone, pace, and level of formality.",
        "warmPeer" => "Respond like a warm, supportive colleague. Be candid and practical.",
        _ => return None,
    })
}

fn expose(data: &Settings) -> Result<Value> {
    let mut out: Settings = data
        .iter()
        .filter(|(k, _)| FIELDS.contains(&k.as_str()))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    let mode = match data.get("followUpBehavior").and_then(Value::as_str) {
        Some("queue") => "queue",
        _ => "steer",
    };
    out.insert("followUpBehavior".into(), json!(mode));
    super::retention::stored(data)?.expose(&mut out);
    out.insert(
        "projects".into(),
        match data.get("projects") {
            Some(v) => projects(v)?,
            None => json!([]),
        },
    );
    Ok(Value::Object(out))
}

impl Application {
    pub fn storage_settings(&self, method: &str, body: &Value) -> Result<Value> {
        let _guard = lock(&WRITES)?;
        match method {
            "GET" => {}
            "PUT" => {
                let path = body["dataDirectory"]
                    .as_str()
                    .filter(|_| body.as_object().is_some_and(|object| object.len() == 1))
                    .ok_or_else(invalid)?;
                if !lock(&self.active)?.is_empty() {
                    return Err(ErrorKind::WouldBlock.into());
                }
                self.sessions.set_data_dir(Path::new(path))?;
            }
            _ => return Err(invalid()),
        }
        Ok(json!({"dataDirectory":self.sessions.data_dir()}))
    }

    pub fn settings(&self, method: &str, body: &Value) -> Result<Value> {
        let _guard = lock(&WRITES)?;
        let path = self.home.join(".gcode/settings.json");
        let mut data = read(&path)?;
        if method == "GET" {
            return expose(&data);
        }
        if !matches!(method, "PUT" | "PATCH") {
            return Err(invalid());
        }
        let changes = body.as_object().ok_or_else(invalid)?;
        let retention = super::retention::FIELDS
            .iter()
            .any(|key| changes.contains_key(*key));
        if retention {
            let current = super::retention::stored(&data)?;
            current.verify(&body["expectedRetention"])?;
            let mut next = Settings::new();
            current.expose(&mut next);
            for key in super::retention::FIELDS {
                if let Some(value) = changes.get(key) {
                    next.insert(key.into(), value.clone());
                }
            }
            data.insert("sessionRetention".into(), Value::Object(next));
        }
        for (key, value) in changes {
            if retention
                && (key == "expectedRetention" || super::retention::FIELDS.contains(&key.as_str()))
            {
                continue;
            }
            if key == "promoteProjects" && changes.len() == 1 {
                promote(&mut data, value)?;
                continue;
            }
            if !FIELDS.contains(&key.as_str()) || key == "projectOrderActivity" {
                return Err(invalid());
            }
            match key.as_str() {
                "responseStyleEnabled" if !value.is_boolean() => return Err(invalid()),
                "responseStylePreset"
                    if !value
                        .as_str()
                        .is_some_and(|name| name == "custom" || style_preset(name).is_some()) =>
                {
                    return Err(invalid())
                }
                "responseStyleCustomInstructions"
                    if !value
                        .as_str()
                        .is_some_and(|text| text.encode_utf16().count() <= 200_000) =>
                {
                    return Err(invalid())
                }
                "hubProjectLayout" => update_layout(&mut data, value)?,
                "followUpBehavior" if !matches!(value.as_str(), Some("queue" | "steer")) => {
                    return Err(invalid())
                }
                "projects" => {
                    let mut rows = projects(value)?;
                    project_icons::retain_metadata(data.get("projects"), &mut rows)?;
                    data.insert(key.clone(), rows);
                }
                "hiddenModels" if !value.is_array() => return Err(invalid()),
                _ => {
                    data.insert(key.clone(), value.clone());
                }
            }
        }
        let response = expose(&data)?;
        write(&path, &data)?;
        Ok(response)
    }

    pub(super) fn command_instructions(
        &self,
        name: &str,
        method: &str,
        body: &Value,
    ) -> Result<Value> {
        let (key, default) = match name {
            "plan" => ("planInstructions", gcode_progress::PLAN_INSTRUCTIONS),
            "goal" => ("goalInstructions", gcode_coding_agent::GOAL_INSTRUCTIONS),
            _ => return Err(invalid()),
        };
        let _guard = lock(&WRITES)?;
        let path = self.home.join(".gcode/settings.json");
        let mut data = read(&path)?;
        match method {
            "GET" => (),
            "PUT" => {
                let text = body["text"]
                    .as_str()
                    .filter(|s| !s.trim().is_empty() && s.encode_utf16().count() <= 20_000)
                    .ok_or_else(invalid)?;
                if text == default {
                    data.remove(key);
                } else {
                    data.insert(key.into(), json!(text));
                }
            }
            "DELETE" => {
                data.remove(key);
            }
            _ => return Err(invalid()),
        }
        if method != "GET" {
            write(&path, &data)?;
        }
        let saved = data.get(key).and_then(Value::as_str);
        Ok(json!({"text":saved.unwrap_or(default),"overridden":saved.is_some()}))
    }

    pub(super) fn configure_prompts(
        &self,
        control: &mut super::Control,
        first: bool,
    ) -> Result<()> {
        let _guard = lock(&WRITES)?;
        let settings = read(&self.home.join(".gcode/settings.json"))?;
        if let Some(text) = settings.get("planInstructions").and_then(Value::as_str) {
            control.plan_instructions = text.into();
        }
        if let Some(text) = settings.get("goalInstructions").and_then(Value::as_str) {
            control.goal_instructions = text.into();
        }
        if !first || settings.get("responseStyleEnabled") != Some(&Value::Bool(true)) {
            return Ok(());
        }
        let preset = settings
            .get("responseStylePreset")
            .and_then(Value::as_str)
            .unwrap_or("concise");
        let style = if preset == "custom" {
            settings
                .get("responseStyleCustomInstructions")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|text| !text.is_empty())
        } else {
            style_preset(preset)
        };
        control.response_style = style.map(str::to_owned);
        Ok(())
    }

    pub fn default_delivery(&self) -> Result<Delivery> {
        Ok(
            if self.settings("GET", &Value::Null)?["followUpBehavior"] == "queue" {
                Delivery::FollowUp
            } else {
                Delivery::Steer
            },
        )
    }
}
