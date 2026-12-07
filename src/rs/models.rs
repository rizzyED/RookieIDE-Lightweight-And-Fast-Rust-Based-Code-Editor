use std::cell::RefCell;
use std::collections::HashSet;
use std::path::Path;
use std::rc::Rc;

use gio::prelude::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineLabelEntry {
    pub line_index: i32, // 0-based
    pub label: String,
    pub description: String,
}

impl LineLabelEntry {
    pub fn new(line_index: i32, label: impl Into<String>, description: impl Into<String>) -> Self {
        Self {
            line_index,
            label: label.into(),
            description: description.into(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct ThemeProfile {
    pub name: String,
    pub app_theme: String,       // "system", "light", "dark"
    pub style_scheme: String,    // "auto" or GtkSourceStyleScheme id
    pub editor_font: String,
    pub terminal_theme: String,  // "vscode-blue", "vscode-dark", "adwaita-dark", "adwaita-light", "solarized-dark", "dracula", "monokai"
    pub terminal_font: String,
    pub tab_width: i32,
    pub show_line_numbers: bool,
    pub file_manager_enabled: bool,
    pub autoclose_enabled: bool,
}

impl ThemeProfile {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        name: impl Into<String>,
        app_theme: impl Into<String>,
        style_scheme: impl Into<String>,
        editor_font: impl Into<String>,
        terminal_theme: impl Into<String>,
        terminal_font: impl Into<String>,
        tab_width: i32,
        show_line_numbers: bool,
        file_manager_enabled: bool,
        autoclose_enabled: bool,
    ) -> Self {
        Self {
            name: name.into(),
            app_theme: app_theme.into(),
            style_scheme: style_scheme.into(),
            editor_font: editor_font.into(),
            terminal_theme: terminal_theme.into(),
            terminal_font: terminal_font.into(),
            tab_width: tab_width.clamp(2, 8),
            show_line_numbers,
            file_manager_enabled,
            autoclose_enabled,
        }
    }

    pub fn default_named(name: impl Into<String>) -> Self {
        Self::new(
            name,
            "dark",
            "auto",
            "Monospace 11",
            "vscode-blue",
            "Monospace 10",
            4,
            true,
            true,
            true,
        )
    }
}

#[derive(Clone, Copy)]
pub struct LanguageFormat {
    pub label: &'static str,
    pub ext: &'static str,
    pub default_name: &'static str,
    pub base_template: &'static str,
}

pub const ORDERED_SECTIONS: &[&str] = &[
    "global", "c", "java", "js", "py", "rs", "html", "htm", "css",
];

pub const LANG_FORMATS: &[LanguageFormat] = &[
    LanguageFormat {
        label: "HTML (.html)",
        ext: "html",
        default_name: "index.html",
        base_template: "<!--\n * RookieIDE\n * %f\n *\n * Copyright 2026 %u\n -->\n<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n    <meta charset=\"UTF-8\">\n    <meta name=\"viewport\" content=\"width=device-width, initial-scale=1.0\">\n    <title>%e</title>\n</head>\n<body>\n    <h1>Hello from RookieIDE</h1>\n</body>\n</html>\n",
    },
    LanguageFormat {
        label: "CSS (.css)",
        ext: "css",
        default_name: "styles.css",
        base_template: "/* RookieIDE\n * %f\n *\n * Copyright 2026 %u\n */\n\n* {\n    box-sizing: border-box;\n}\n\nbody {\n    margin: 0;\n    font-family: system-ui, sans-serif;\n}\n",
    },
    LanguageFormat {
        label: "Java (.java)",
        ext: "java",
        default_name: "Main.java",
        base_template: "/*\n * RookieIDE\n * %f\n *\n * Copyright 2026 %u\n */\n\npublic class %e {\n    public static void main(String[] args) {\n        System.out.println(\"Hello from RookieIDE!\");\n    }\n}\n",
    },
    LanguageFormat {
        label: "JavaScript (.js)",
        ext: "js",
        default_name: "script.js",
        base_template: "/*\n * RookieIDE\n * %f\n *\n * Copyright 2026 %u\n */\n\n\"use strict\";\n\nfunction main() {\n    console.log(\"Hello from RookieIDE!\");\n}\n\nmain();\n",
    },
    LanguageFormat {
        label: "C (.c)",
        ext: "c",
        default_name: "main.c",
        base_template: "/*\n * RookieIDE\n * %f\n *\n * Copyright 2026 %u\n */\n\n#include <stdio.h>\n\nint main(void) {\n    printf(\"Hello from RookieIDE!\\n\");\n    return 0;\n}\n",
    },
    LanguageFormat {
        label: "Python (.py)",
        ext: "py",
        default_name: "main.py",
        base_template: "# RookieIDE\n# %f\n#\n# Copyright 2026 %u\n\n\ndef main() -> None:\n    print(\"Hello from RookieIDE!\")\n\n\nif __name__ == \"__main__\":\n    main()\n",
    },
    LanguageFormat {
        label: "Rust (.rs)",
        ext: "rs",
        default_name: "main.rs",
        base_template: "/*\n * RookieIDE\n * %f\n *\n * Copyright 2026 %u\n */\n\nfn main() {\n    println!(\"Hello from RookieIDE!\");\n}\n",
    },
    LanguageFormat {
        label: "Plain Text",
        ext: "",
        default_name: "untitled.txt",
        base_template: "RookieIDE\n%f\n\nCopyright 2026 %u\n\n",
    },
];

pub struct EditorTabData {
    pub file: Option<gio::File>,
    pub buffer: sourceview5::Buffer,
    pub view: sourceview5::View,
    pub gutter_renderer: crate::editor_view::RookieGutterRenderer,
    pub dirty: bool,
    pub selected_line_start: i32,
    pub selected_line_end: i32,
    pub error_lines: HashSet<i32>,
    pub line_labels: Vec<LineLabelEntry>,
}

impl EditorTabData {
    pub fn new(
        file: Option<gio::File>,
        buffer: sourceview5::Buffer,
        view: sourceview5::View,
        gutter_renderer: crate::editor_view::RookieGutterRenderer,
    ) -> Self {
        Self {
            file,
            buffer,
            view,
            gutter_renderer,
            dirty: false,
            selected_line_start: 0,
            selected_line_end: 0,
            error_lines: HashSet::new(),
            line_labels: Vec::new(),
        }
    }

    pub fn find_label_for_line(&self, line_idx: i32) -> Option<&LineLabelEntry> {
        self.line_labels.iter().find(|e| e.line_index == line_idx)
    }

    pub fn set_label_for_line(&mut self, line_idx: i32, name: String, desc: String) {
        if let Some(existing) = self.line_labels.iter_mut().find(|e| e.line_index == line_idx) {
            existing.label = name;
            existing.description = desc;
            return;
        }
        self.line_labels.push(LineLabelEntry::new(line_idx, name, desc));
    }

    pub fn remove_label_for_line(&mut self, line_idx: i32) -> bool {
        if let Some(pos) = self.line_labels.iter().position(|e| e.line_index == line_idx) {
            self.line_labels.remove(pos);
            true
        } else {
            false
        }
    }

    pub fn label_lines_set(&self) -> HashSet<i32> {
        self.line_labels.iter().map(|e| e.line_index).collect()
    }
}

const TAB_DATA_KEY: &str = "rookie-tab-data";

pub fn attach_tab_data<O: ObjectExt>(obj: &O, data: Rc<RefCell<EditorTabData>>) {
    // GTK/GLib widgets and tab pages live solely on the main thread.
    unsafe {
        obj.set_data::<Rc<RefCell<EditorTabData>>>(TAB_DATA_KEY, data);
    }
}

pub fn get_tab_data<O: ObjectExt>(obj: &O) -> Option<Rc<RefCell<EditorTabData>>> {
    unsafe { obj.data::<Rc<RefCell<EditorTabData>>>(TAB_DATA_KEY).map(|p| Rc::clone(p.as_ref())) }
}

pub fn get_extension(filename: &str) -> String {
    match filename.rfind('.') {
        Some(dot) if dot > 0 && dot < filename.len() - 1 => filename[dot + 1..].to_string(),
        _ => String::new(),
    }
}

pub fn strip_extension(filename: &str) -> String {
    match filename.rfind('.') {
        Some(dot) if dot > 0 => filename[..dot].to_string(),
        _ => filename.to_string(),
    }
}

pub fn find_format_for_path(path: &str) -> LanguageFormat {
    let base = Path::new(path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(path);
    let ext = get_extension(base).to_lowercase();
    for &fmt in LANG_FORMATS {
        if !fmt.ext.is_empty() && fmt.ext == ext {
            return fmt;
        }
    }
    LANG_FORMATS[LANG_FORMATS.len() - 1]
}

pub fn sanitize_java_identifier(raw: &str) -> String {
    let mut out = String::new();
    for (i, c) in raw.chars().enumerate() {
        let valid = c.is_ascii_alphabetic() || c == '_' || (i > 0 && c.is_ascii_digit());
        if valid {
            out.push(c);
        }
    }
    if out.is_empty() {
        "Main".to_string()
    } else {
        out
    }
}

pub fn get_copyright_holder() -> String {
    if let Ok(user) = std::env::var("USER") {
        let t = user.trim();
        if !t.is_empty() {
            return t.to_string();
        }
    }
    if let Ok(user) = std::env::var("USERNAME") {
        let t = user.trim();
        if !t.is_empty() {
            return t.to_string();
        }
    }
    let user_name = glib::user_name();
    let s = user_name.to_string_lossy();
    let t = s.trim();
    if !t.is_empty() && t.to_lowercase() != "unknown" {
        return t.to_string();
    }
    let real_name = glib::real_name();
    let r = real_name.to_string_lossy();
    let rt = r.trim();
    if !rt.is_empty() && rt.to_lowercase() != "unknown" {
        return rt.to_string();
    }
    "User".to_string()
}

pub fn build_starter_content(fmt: LanguageFormat, filename: &str) -> String {
    let stem = strip_extension(filename);
    let target_name = if fmt.ext == "java" {
        sanitize_java_identifier(&stem)
    } else {
        stem
    };
    fmt.base_template
        .replace("%e", &target_name)
        .replace("%f", filename)
        .replace("%u", &get_copyright_holder())
}

pub fn clean_tab_title(raw: &str) -> String {
    raw.replace('*', "").trim().to_string()
}

pub fn tab_storage_key(data: &EditorTabData, page: Option<&adw::TabPage>) -> String {
    if let Some(ref f) = data.file
        && let Some(p) = f.path()
    {
        let s = p.to_string_lossy();
        if !s.is_empty() {
            return format!("file:{s}");
        }
    }
    let raw = page
        .map(|p| clean_tab_title(&p.title()))
        .unwrap_or_else(|| "Untitled".to_string());
    let name = if raw.is_empty() { "Untitled" } else { &raw };
    format!("tab:{name}")
}
