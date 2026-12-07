use crate::models::ThemeProfile;

pub const APP_THEME_IDS: &[&str] = &["system", "light", "dark"];
pub const APP_THEME_LABELS: &[&str] = &["Follow System", "Light", "Dark"];

pub const TERM_THEME_IDS: &[&str] = &["default", "vscode-dark", "nord", "dracula"];
pub const TERM_THEME_LABELS: &[&str] = &["Default", "VS Code Dark", "Nord", "Dracula"];

/// Dark terminal themes as (id, background, foreground).
const TERM_COLORS: &[(&str, &str, &str)] = &[
    ("vscode-dark", "#1e1e1e", "#d4d4d4"),
    ("nord", "#2e3440", "#d8dee9"),
    ("dracula", "#282a36", "#f8f8f2"),
];

fn terminal_colors(term_theme_id: &str) -> Option<(&'static str, &'static str)> {
    TERM_COLORS
        .iter()
        .find(|(id, _, _)| *id == term_theme_id)
        .map(|&(_, bg, fg)| (bg, fg))
}

/// libadwaita color scheme for a profile's `app_theme` id.
pub fn app_color_scheme(theme_id: &str) -> adw::ColorScheme {
    match theme_id {
        "light" => adw::ColorScheme::ForceLight,
        "dark" => adw::ColorScheme::ForceDark,
        _ => adw::ColorScheme::Default,
    }
}

/// Whether the UI is dark for a profile's `app_theme` id (follows the system for "system").
pub fn effective_dark(theme_id: &str) -> bool {
    match theme_id {
        "light" => false,
        "dark" => true,
        _ => adw::StyleManager::default().is_dark(),
    }
}

/// Registers a CSS provider for the default display. GTK keeps its own reference, so
/// callers only need to hold on to providers they intend to reload later.
fn register_provider(provider: &gtk::CssProvider, priority_offset: u32) {
    if let Some(display) = gdk::Display::default() {
        gtk::style_context_add_provider_for_display(
            &display,
            provider,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + priority_offset,
        );
    }
}

fn static_provider(css: &str, priority_offset: u32) {
    let provider = gtk::CssProvider::new();
    provider.load_from_string(css);
    register_provider(&provider, priority_offset);
}

pub struct ThemeProviders {
    vscode_theme_provider: gtk::CssProvider,
    editor_font_provider: gtk::CssProvider,
    applied_theme_key: Option<String>,
    last_editor_font_css: Option<String>,
}

impl Default for ThemeProviders {
    fn default() -> Self {
        Self::new()
    }
}

impl ThemeProviders {
    pub fn new() -> Self {
        static_provider(
            r#"
            entry.search-no-match,
            searchentry.search-no-match {
                border-color: @error_color;
            }
            "#,
            0,
        );

        let vscode_theme_provider = gtk::CssProvider::new();
        register_provider(&vscode_theme_provider, 1);
        let editor_font_provider = gtk::CssProvider::new();
        register_provider(&editor_font_provider, 2);

        static_provider(
            r#"
            .tabbar tab.needs-attention,
            .tabbar tab.needs-attention:selected,
            .tabbar tab.needs-attention:hover {
                font-weight: 700;
            }
            "#,
            3,
        );

        Self {
            vscode_theme_provider,
            editor_font_provider,
            applied_theme_key: None,
            last_editor_font_css: None,
        }
    }

    pub fn apply_vscode_css(&mut self, dark: bool, term_theme_id: &str, auto_scheme: bool) {
        let key = format!("{term_theme_id}:{dark}:{auto_scheme}");
        if self.applied_theme_key.as_deref() == Some(key.as_str()) {
            return;
        }
        self.applied_theme_key = Some(key);

        let css = if dark {
            terminal_colors(term_theme_id)
                .map(|(bg, fg)| {
                    format!(
                        "terminal, vte-terminal {{ background-color: {bg}; color: {fg}; }}"
                    )
                })
                .unwrap_or_default()
        } else {
            String::new()
        };
        self.vscode_theme_provider.load_from_string(&css);
    }

    pub fn apply_editor_font(&mut self, font_str: &str) {
        let css = build_editor_font_css(font_str);
        if self.last_editor_font_css.as_deref() != Some(css.as_str()) {
            self.editor_font_provider.load_from_string(&css);
            self.last_editor_font_css = Some(css);
        }
    }
}

/// Applies the profile's terminal colors to the VTE terminal. VTE ignores CSS colors,
/// so this is what actually themes it.
#[cfg(feature = "vte")]
pub fn apply_terminal_profile(terminal: &vte4::Terminal, profile: &ThemeProfile) {
    use vte4::prelude::*;

    let colors = if effective_dark(&profile.app_theme) {
        terminal_colors(&profile.terminal_theme)
            .and_then(|(bg, fg)| Some((gdk::RGBA::parse(bg).ok()?, gdk::RGBA::parse(fg).ok()?)))
    } else {
        None
    };
    match colors {
        Some((bg, fg)) => terminal.set_colors(Some(&fg), Some(&bg), &[]),
        None => terminal.set_colors(None, None, &[]),
    }
}

fn build_editor_font_css(font_str: &str) -> String {
    // The name goes inside a quoted CSS string, so strip anything that could end it.
    let family: String = font_str
        .trim()
        .chars()
        .filter(|c| !matches!(c, '"' | '\\' | '{' | '}' | ';'))
        .collect();
    if family.is_empty() {
        return String::new();
    }
    format!(
        r#"
        textview.rookie-editor,
        .rookie-editor textview {{
            font-family: "{family}", monospace;
        }}
        "#
    )
}

pub fn resolve_style_scheme(
    scheme_mgr: &sourceview5::StyleSchemeManager,
    profile: &ThemeProfile,
    dark: bool,
) -> Option<sourceview5::StyleScheme> {
    let candidate = profile.style_scheme.trim();

    if !candidate.is_empty()
        && candidate != "auto"
        && let Some(scheme) = scheme_mgr.scheme(candidate)
    {
        return Some(scheme);
    }

    if dark {
        scheme_mgr
            .scheme("Adwaita-dark")
            .or_else(|| scheme_mgr.scheme("Adwaita"))
            .or_else(|| scheme_mgr.scheme("classic"))
    } else {
        scheme_mgr
            .scheme("Adwaita")
            .or_else(|| scheme_mgr.scheme("classic"))
    }
}
