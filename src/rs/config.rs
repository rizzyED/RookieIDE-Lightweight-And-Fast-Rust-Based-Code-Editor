use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use crate::models::{LineLabelEntry, ORDERED_SECTIONS, ThemeProfile};

pub struct ConfigPaths {
    pub commands_path: PathBuf,
    pub session_path: PathBuf,
    pub profiles_path: PathBuf,
    pub labels_path: PathBuf,
}

impl ConfigPaths {
    pub fn new() -> Self {
        let home = glib::home_dir();
        let config_dir = home.join(".config").join("rookie-ide");
        Self {
            commands_path: config_dir.join("commands.conf"),
            session_path: config_dir.join("session.conf"),
            profiles_path: config_dir.join("profiles.conf"),
            labels_path: config_dir.join("line_labels.conf"),
        }
    }
}

pub fn default_make_command() -> &'static str {
    if cfg!(windows) {
        "mingw32-make"
    } else {
        "make"
    }
}

pub fn load_default_commands() -> HashMap<String, HashMap<String, String>> {
    let mut cmds: HashMap<String, HashMap<String, String>> = HashMap::new();
    let mut set = |sec: &str, act: &str, cmd: &str| {
        cmds.entry(sec.to_string())
            .or_default()
            .insert(act.to_string(), cmd.to_string());
    };

    if cfg!(windows) {
        set("global", "make", "mingw32-make");
        set("c", "compile", "gcc -O2 -Wall -Wextra \"%f\" -o \"%e.exe\"");
        set(
            "c",
            "run",
            "gcc -O2 -Wall -Wextra \"%f\" -o \"%e.exe\" && \"%e.exe\"",
        );
        set("java", "compile", "javac \"%f\"");
        set("java", "run", "javac \"%f\" && java \"%e\"");
        set("js", "compile", "node --check \"%f\"");
        set("js", "run", "node \"%f\"");
        set("py", "compile", "python -m py_compile \"%f\"");
        set("py", "run", "python \"%f\"");
        set("rs", "compile", "rustc -O \"%f\" -o \"%e.exe\"");
        set("rs", "run", "rustc -O \"%f\" -o \"%e.exe\" && \"%e.exe\"");
        set("html", "compile", "echo HTML has no compile step.");
        set("html", "run", "start \"\" \"%f\"");
        set("htm", "compile", "echo HTML has no compile step.");
        set("htm", "run", "start \"\" \"%f\"");
        set("css", "compile", "echo CSS has no compile step.");
        set("css", "run", "echo Link %f in an HTML file to preview.");
    } else {
        set("global", "make", "make");
        set("c", "compile", "gcc -O2 -Wall -Wextra \"%f\" -o \"%e\"");
        set(
            "c",
            "run",
            "gcc -O2 -Wall -Wextra \"%f\" -o \"%e\" && ./\"%e\"",
        );
        set("java", "compile", "javac \"%f\"");
        set("java", "run", "javac \"%f\" && java \"%e\"");
        set("js", "compile", "node --check \"%f\"");
        set("js", "run", "node \"%f\"");
        set("py", "compile", "python3 -m py_compile \"%f\"");
        set("py", "run", "python3 \"%f\"");
        set("rs", "compile", "rustc -O \"%f\" -o \"%e\"");
        set("rs", "run", "rustc -O \"%f\" -o \"%e\" && ./\"%e\"");
        set("html", "compile", "echo \"HTML has no compile step.\"");
        set("html", "run", "xdg-open \"%f\" >/dev/null 2>&1 &");
        set("htm", "compile", "echo \"HTML has no compile step.\"");
        set("htm", "run", "xdg-open \"%f\" >/dev/null 2>&1 &");
        set("css", "compile", "echo \"CSS has no compile step.\"");
        set("css", "run", "echo \"Link %f in an HTML file to preview.\"");
    }

    cmds
}

pub fn load_user_commands(
    path: &Path,
    cmds: &mut HashMap<String, HashMap<String, String>>,
    last_snapshot: &mut Option<String>,
) {
    if !path.exists() {
        save_user_commands(path, cmds, last_snapshot);
        return;
    }

    match fs::read_to_string(path) {
        Ok(content) => {
            let mut current_section = "global".to_string();
            for raw_line in content.lines() {
                let line = raw_line.trim();
                if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
                    continue;
                }
                if line.starts_with('[') && line.ends_with(']') && line.len() >= 2 {
                    current_section = line[1..line.len() - 1].trim().to_lowercase();
                    continue;
                }
                if let Some(eq) = line.find('=')
                    && eq > 0
                {
                    let key = line[..eq].trim().to_lowercase();
                    let val = line[eq + 1..].trim().to_string();
                    cmds.entry(current_section.clone())
                        .or_default()
                        .insert(key, val);
                }
            }
        }
        Err(err) => {
            eprintln!("Warning: Failed to read commands config: {err}");
        }
    }
}

pub fn save_user_commands(
    path: &Path,
    cmds: &HashMap<String, HashMap<String, String>>,
    last_snapshot: &mut Option<String>,
) {
    let mut out = String::new();
    out.push_str("# RookieIDE Build Commands\n");
    out.push_str("# Placeholders: %f = filename, %e = name without ext, %d = directory\n\n");

    let mut seen: HashSet<&str> = HashSet::new();
    for &sec_name in ORDERED_SECTIONS {
        if let Some(sec) = cmds.get(sec_name) {
            append_cmd_section(&mut out, sec_name, sec);
            seen.insert(sec_name);
        }
    }

    let mut extras: Vec<&String> = cmds
        .keys()
        .filter(|k| !seen.contains(k.as_str()))
        .collect();
    extras.sort();
    for sec_name in extras {
        if let Some(sec) = cmds.get(sec_name) {
            append_cmd_section(&mut out, sec_name, sec);
        }
    }

    if last_snapshot.as_deref() == Some(out.as_str()) {
        return;
    }

    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    match fs::write(path, &out) {
        Ok(()) => *last_snapshot = Some(out),
        Err(err) => eprintln!("Warning: Failed to save commands config: {err}"),
    }
}

fn append_cmd_section(out: &mut String, sec_name: &str, sec: &HashMap<String, String>) {
    out.push_str(&format!("[{sec_name}]\n"));
    let mut keys: Vec<&String> = sec.keys().collect();
    keys.sort();
    for k in keys {
        if let Some(v) = sec.get(k) {
            out.push_str(&format!("{k}={v}\n"));
        }
    }
    out.push('\n');
}

pub fn sanitize_profile_name(raw: &str) -> String {
    raw.trim()
        .replace(['[', ']', '='], "")
        .trim()
        .to_string()
}

pub fn load_default_profiles(
    profiles: &mut HashMap<String, ThemeProfile>,
    order: &mut Vec<String>,
) {
    let register = |p: ThemeProfile,
                    profiles: &mut HashMap<String, ThemeProfile>,
                    order: &mut Vec<String>| {
        if !profiles.contains_key(&p.name) {
            order.push(p.name.clone());
        }
        profiles.insert(p.name.clone(), p);
    };

    register(
        ThemeProfile::new(
            "VS Code Blue",
            "dark",
            "auto",
            "Monospace 11",
            "vscode-blue",
            "Monospace 10",
            4,
            true,
            true,
            true,
        ),
        profiles,
        order,
    );
    register(
        ThemeProfile::new(
            "Default",
            "dark",
            "auto",
            "Monospace 11",
            "adwaita-dark",
            "Monospace 10",
            4,
            true,
            true,
            true,
        ),
        profiles,
        order,
    );
    register(
        ThemeProfile::new(
            "VS Code Dark",
            "dark",
            "auto",
            "Monospace 11",
            "vscode-dark",
            "Monospace 10",
            4,
            true,
            true,
            true,
        ),
        profiles,
        order,
    );
    register(
        ThemeProfile::new(
            "Dark Focus",
            "dark",
            "Adwaita-dark",
            "Monospace 11",
            "dracula",
            "Monospace 10",
            4,
            true,
            true,
            true,
        ),
        profiles,
        order,
    );
    register(
        ThemeProfile::new(
            "Light Paper",
            "light",
            "Adwaita",
            "Monospace 11",
            "adwaita-light",
            "Monospace 10",
            4,
            true,
            true,
            true,
        ),
        profiles,
        order,
    );
}

pub fn load_user_profiles(
    path: &Path,
    profiles: &mut HashMap<String, ThemeProfile>,
    order: &mut Vec<String>,
    active_profile_name: &mut String,
    last_snapshot: &mut Option<String>,
) {
    if !path.exists() {
        save_user_profiles(path, profiles, order, active_profile_name, last_snapshot);
        return;
    }

    match fs::read_to_string(path) {
        Ok(content) => {
            let mut current_name: Option<String> = None;
            for raw_line in content.lines() {
                let line = raw_line.trim();
                if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
                    continue;
                }
                if line.starts_with('[') && line.ends_with(']') && line.len() >= 2 {
                    let sec = sanitize_profile_name(&line[1..line.len() - 1]);
                    if sec.is_empty() || sec.eq_ignore_ascii_case("general") {
                        current_name = None;
                    } else {
                        if !profiles.contains_key(&sec) {
                            order.push(sec.clone());
                            profiles.insert(sec.clone(), ThemeProfile::default_named(&sec));
                        }
                        current_name = Some(sec);
                    }
                    continue;
                }

                let Some(eq) = line.find('=') else {
                    continue;
                };
                if eq == 0 {
                    continue;
                }
                let key = line[..eq].trim().to_lowercase();
                let val = line[eq + 1..].trim();

                match current_name {
                    None => {
                        if key == "active" && !val.is_empty() {
                            let clean = sanitize_profile_name(val);
                            if !clean.is_empty() {
                                *active_profile_name = clean;
                            }
                        }
                    }
                    Some(ref sec) => {
                        if let Some(prof) = profiles.get_mut(sec) {
                            match key.as_str() {
                                "app_theme" => prof.app_theme = val.to_string(),
                                "style_scheme" => prof.style_scheme = val.to_string(),
                                "editor_font" if !val.is_empty() => {
                                    prof.editor_font = val.to_string();
                                }
                                "terminal_theme" => prof.terminal_theme = val.to_string(),
                                "terminal_font" if !val.is_empty() => {
                                    prof.terminal_font = val.to_string();
                                }
                                "tab_width" => {
                                    if let Ok(w) = val.parse::<i32>() {
                                        prof.tab_width = w.clamp(2, 8);
                                    }
                                }
                                "show_line_numbers" => {
                                    prof.show_line_numbers =
                                        val.eq_ignore_ascii_case("true") || val == "1";
                                }
                                "file_manager_enabled" => {
                                    prof.file_manager_enabled =
                                        val.eq_ignore_ascii_case("true") || val == "1";
                                }
                                "autoclose_enabled" => {
                                    prof.autoclose_enabled =
                                        val.eq_ignore_ascii_case("true") || val == "1";
                                }
                                _ => {}
                            }
                        }
                    }
                }
            }

            if !profiles.contains_key(active_profile_name) {
                order.push(active_profile_name.clone());
                profiles.insert(
                    active_profile_name.clone(),
                    ThemeProfile::default_named(active_profile_name.as_str()),
                );
            }
        }
        Err(err) => {
            eprintln!("Warning: Failed to load profiles: {err}");
        }
    }
}

pub fn save_user_profiles(
    path: &Path,
    profiles: &HashMap<String, ThemeProfile>,
    order: &[String],
    active_profile_name: &str,
    last_snapshot: &mut Option<String>,
) {
    let mut out = String::new();
    out.push_str("# RookieIDE Theme Profiles\n\n");
    out.push_str("[general]\n");
    out.push_str(&format!("active={active_profile_name}\n\n"));

    for name in order {
        let Some(prof) = profiles.get(name) else {
            continue;
        };
        out.push_str(&format!("[{}]\n", prof.name));
        out.push_str(&format!("app_theme={}\n", prof.app_theme));
        out.push_str(&format!("style_scheme={}\n", prof.style_scheme));
        out.push_str(&format!("editor_font={}\n", prof.editor_font));
        out.push_str(&format!("terminal_theme={}\n", prof.terminal_theme));
        out.push_str(&format!("terminal_font={}\n", prof.terminal_font));
        out.push_str(&format!("tab_width={}\n", prof.tab_width));
        out.push_str(&format!(
            "show_line_numbers={}\n",
            if prof.show_line_numbers { "true" } else { "false" }
        ));
        out.push_str(&format!(
            "file_manager_enabled={}\n",
            if prof.file_manager_enabled { "true" } else { "false" }
        ));
        out.push_str(&format!(
            "autoclose_enabled={}\n\n",
            if prof.autoclose_enabled { "true" } else { "false" }
        ));
    }

    if last_snapshot.as_deref() == Some(out.as_str()) {
        return;
    }

    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    match fs::write(path, &out) {
        Ok(()) => *last_snapshot = Some(out),
        Err(err) => eprintln!("Warning: Failed to save profiles: {err}"),
    }
}

pub fn escape_label_str(raw: &str) -> String {
    raw.replace('\\', "\\\\")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
}

pub fn unescape_label_str(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.peek().copied() {
                Some('n') => {
                    out.push('\n');
                    chars.next();
                }
                Some('r') => {
                    out.push('\r');
                    chars.next();
                }
                Some('\\') => {
                    out.push('\\');
                    chars.next();
                }
                _ => out.push(c),
            }
        } else {
            out.push(c);
        }
    }
    out
}

pub fn load_user_line_labels(path: &Path) -> HashMap<String, Vec<LineLabelEntry>> {
    let mut map: HashMap<String, Vec<LineLabelEntry>> = HashMap::new();
    if !path.exists() {
        return map;
    }

    let Ok(content) = fs::read_to_string(path) else {
        return map;
    };

    let mut cur_key: Option<String> = None;
    let mut cur_line: i32 = -1;
    let mut cur_label = String::new();
    let mut cur_desc = String::new();
    let mut has_line = false;
    let mut has_label = false;
    let mut has_desc = false;

    let flush_item = |map: &mut HashMap<String, Vec<LineLabelEntry>>,
                      cur_key: &Option<String>,
                      cur_line: &mut i32,
                      cur_label: &mut String,
                      cur_desc: &mut String,
                      has_line: &mut bool,
                      has_label: &mut bool,
                      has_desc: &mut bool| {
        if let Some(key) = cur_key
            && (*has_line || *has_label || *has_desc)
            && *cur_line >= 0
        {
            let mut name = cur_label.trim().to_string();
            if name.is_empty() {
                name = (*cur_line + 1).to_string();
            }
            map.entry(key.clone())
                .or_default()
                .push(LineLabelEntry::new(*cur_line, name, cur_desc.trim()));
        }
        *cur_line = -1;
        cur_label.clear();
        cur_desc.clear();
        *has_line = false;
        *has_label = false;
        *has_desc = false;
    };

    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') && line.len() >= 2 {
            flush_item(
                &mut map,
                &cur_key,
                &mut cur_line,
                &mut cur_label,
                &mut cur_desc,
                &mut has_line,
                &mut has_label,
                &mut has_desc,
            );
            let sec_raw = &line[1..line.len() - 1];
            let decoded = if let Some(rest) = sec_raw.strip_prefix("file:") {
                format!("file:{}", unescape_label_str(rest))
            } else if let Some(rest) = sec_raw.strip_prefix("tab:") {
                format!("tab:{}", unescape_label_str(rest))
            } else {
                unescape_label_str(sec_raw)
            };
            map.entry(decoded.clone()).or_default();
            cur_key = Some(decoded);
            continue;
        }

        let Some(eq) = line.find('=') else {
            continue;
        };
        if eq == 0 || cur_key.is_none() {
            continue;
        }
        let k = line[..eq].trim().to_lowercase();
        let v = &line[eq + 1..];

        match k.as_str() {
            "line" => {
                if has_line {
                    flush_item(
                        &mut map,
                        &cur_key,
                        &mut cur_line,
                        &mut cur_label,
                        &mut cur_desc,
                        &mut has_line,
                        &mut has_label,
                        &mut has_desc,
                    );
                }
                if let Ok(one_based) = v.trim().parse::<i32>() {
                    cur_line = one_based - 1;
                    has_line = true;
                }
            }
            "label" => {
                if has_label && !has_line {
                    flush_item(
                        &mut map,
                        &cur_key,
                        &mut cur_line,
                        &mut cur_label,
                        &mut cur_desc,
                        &mut has_line,
                        &mut has_label,
                        &mut has_desc,
                    );
                }
                cur_label = unescape_label_str(v.trim());
                has_label = true;
            }
            "desc" => {
                if has_desc && !has_line {
                    flush_item(
                        &mut map,
                        &cur_key,
                        &mut cur_line,
                        &mut cur_label,
                        &mut cur_desc,
                        &mut has_line,
                        &mut has_label,
                        &mut has_desc,
                    );
                }
                cur_desc = unescape_label_str(v.trim());
                has_desc = true;
            }
            _ => {}
        }
    }

    flush_item(
        &mut map,
        &cur_key,
        &mut cur_line,
        &mut cur_label,
        &mut cur_desc,
        &mut has_line,
        &mut has_label,
        &mut has_desc,
    );

    map
}

pub fn save_user_line_labels(
    path: &Path,
    labels_by_key: &HashMap<String, Vec<LineLabelEntry>>,
    last_snapshot: &mut Option<String>,
) {
    let mut out = String::new();
    out.push_str("# RookieIDE Saved Line Labels\n\n");

    let mut keys: Vec<&String> = labels_by_key.keys().collect();
    keys.sort();
    for storage_key in keys {
        let Some(arr) = labels_by_key.get(storage_key) else {
            continue;
        };
        if arr.is_empty() {
            continue;
        }
        let section_header = if let Some(rest) = storage_key.strip_prefix("file:") {
            format!("[file:{}]", escape_label_str(rest))
        } else if let Some(rest) = storage_key.strip_prefix("tab:") {
            format!("[tab:{}]", escape_label_str(rest))
        } else {
            format!("[{}]", escape_label_str(storage_key))
        };
        out.push_str(&format!("{section_header}\n"));
        for item in arr {
            out.push_str(&format!("line={}\n", item.line_index + 1));
            out.push_str(&format!("label={}\n", escape_label_str(&item.label)));
            out.push_str(&format!("desc={}\n", escape_label_str(&item.description)));
        }
        out.push('\n');
    }

    if last_snapshot.as_deref() == Some(out.as_str()) {
        return;
    }

    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    match fs::write(path, &out) {
        Ok(()) => *last_snapshot = Some(out),
        Err(err) => eprintln!("Warning: Failed to save line labels: {err}"),
    }
}
