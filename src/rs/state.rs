use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use adw::prelude::*;
use sourceview5::prelude::*;

use crate::config::{
    ConfigPaths, default_make_command, load_default_commands, load_default_profiles,
    load_user_commands, load_user_line_labels, load_user_profiles, save_user_commands,
    save_user_line_labels, save_user_profiles,
};
use crate::models::{
    EditorTabData, LineLabelEntry, ThemeProfile, clean_tab_title, get_extension,
    get_tab_data, tab_storage_key,
};
use crate::runner::{line_looks_like_error, sanitize_output_text};
use crate::themes::{ThemeProviders, app_color_scheme, effective_dark, resolve_style_scheme};

/// Log views keep at most this many lines so long sessions don't grow without bound.
const MAX_LOG_LINES: i32 = 5000;

/// Tab title without the unsaved marker, never empty.
pub fn display_title(page: &adw::TabPage) -> String {
    let title = clean_tab_title(&page.title());
    if title.is_empty() {
        "Untitled".to_string()
    } else {
        title
    }
}

fn cancel_source(slot: &RefCell<Option<glib::SourceId>>) {
    if let Some(id) = slot.borrow_mut().take() {
        id.remove();
    }
}

pub struct AppState {
    pub window: adw::ApplicationWindow,
    pub tab_view: adw::TabView,
    pub title_widget: adw::WindowTitle,

    pub main_paned: gtk::Paned,
    pub editor_paned: gtk::Paned,
    pub file_sidebar: gtk::Box,
    pub fm_dir_label: gtk::Label,
    pub fm_list_box: gtk::ListBox,
    pub current_fm_dir: RefCell<PathBuf>,
    pub last_fm_rendered_dir: RefCell<Option<PathBuf>>,
    pub initial_layout_applied: Cell<bool>,
    pub user_adjusted_sidebar_split: Cell<bool>,
    pub syncing_sidebar_position: Cell<bool>,

    pub line_label_entry: gtk::Entry,
    pub line_desc_entry: gtk::Entry,
    pub line_labels_list: gtk::ListBox,

    pub search_entry: gtk::SearchEntry,

    pub bottom_stack: gtk::Stack,
    pub status_tab_btn: gtk::ToggleButton,
    pub compiler_tab_btn: gtk::ToggleButton,
    #[cfg(feature = "vte")]
    pub terminal_tab_btn: gtk::ToggleButton,
    #[cfg(feature = "vte")]
    pub terminal: vte4::Terminal,
    pub syncing_bottom_tabs: Cell<bool>,

    pub status_view: gtk::TextView,
    pub status_buffer: gtk::TextBuffer,
    pub compiler_view: gtk::TextView,
    pub compiler_buffer: gtk::TextBuffer,
    pub compiler_error_tag: RefCell<Option<gtk::TextTag>>,

    pub token_popover: RefCell<Option<(gtk::Popover, gtk::ListBox)>>,
    pub token_suggest_idle: RefCell<Option<glib::SourceId>>,

    pub lang_mgr: sourceview5::LanguageManager,
    pub scheme_mgr: sourceview5::StyleSchemeManager,
    pub cached_scheme: RefCell<Option<sourceview5::StyleScheme>>,
    pub theme_providers: RefCell<ThemeProviders>,
    pub applying_profile: Cell<bool>,

    pub cmd_revealer: gtk::Revealer,
    pub active_lang_label: gtk::Label,
    pub compile_entry: gtk::Entry,
    pub make_entry: gtk::Entry,
    pub run_entry: gtk::Entry,
    pub syncing_entries: Cell<bool>,
    pub syncing_title: Cell<bool>,
    pub restoring_session: Cell<bool>,
    pub closing_tab: Cell<bool>,
    pub force_closing_window: Cell<bool>,

    pub save_session_timeout: RefCell<Option<glib::SourceId>>,
    pub save_cmds_timeout: RefCell<Option<glib::SourceId>>,
    pub save_profiles_timeout: RefCell<Option<glib::SourceId>>,
    pub save_labels_timeout: RefCell<Option<glib::SourceId>>,
    pub apply_profile_idle: RefCell<Option<glib::SourceId>>,

    pub last_session_snapshot: RefCell<Option<String>>,
    pub last_cmds_snapshot: RefCell<Option<String>>,
    pub last_profiles_snapshot: RefCell<Option<String>>,
    pub last_labels_snapshot: RefCell<Option<String>>,

    pub build_cmds: RefCell<HashMap<String, HashMap<String, String>>>,
    pub profiles: RefCell<HashMap<String, ThemeProfile>>,
    pub profile_order: RefCell<Vec<String>>,
    pub active_profile_name: RefCell<String>,
    pub saved_labels_by_key: RefCell<HashMap<String, Vec<LineLabelEntry>>>,
    pub paths: ConfigPaths,
}

impl AppState {
    pub fn init_configs(
        paths: &ConfigPaths,
    ) -> (
        HashMap<String, HashMap<String, String>>,
        HashMap<String, ThemeProfile>,
        Vec<String>,
        String,
        HashMap<String, Vec<LineLabelEntry>>,
        Option<String>,
        Option<String>,
    ) {
        let mut build_cmds = load_default_commands();
        let mut last_cmds_snap = None;
        load_user_commands(&paths.commands_path, &mut build_cmds, &mut last_cmds_snap);

        let mut profiles = HashMap::new();
        let mut profile_order = Vec::new();
        load_default_profiles(&mut profiles, &mut profile_order);
        let mut active_profile_name = "VS Code Blue".to_string();
        let mut last_profiles_snap = None;
        load_user_profiles(
            &paths.profiles_path,
            &mut profiles,
            &mut profile_order,
            &mut active_profile_name,
            &mut last_profiles_snap,
        );

        let saved_labels = load_user_line_labels(&paths.labels_path);

        (
            build_cmds,
            profiles,
            profile_order,
            active_profile_name,
            saved_labels,
            last_cmds_snap,
            last_profiles_snap,
        )
    }

    pub fn active_profile(&self) -> ThemeProfile {
        let active_name = self.active_profile_name.borrow().clone();
        let profiles = self.profiles.borrow();
        if let Some(p) = profiles.get(&active_name) {
            return p.clone();
        }
        if let Some(p) = profiles.get("VS Code Blue") {
            return p.clone();
        }
        if let Some(p) = profiles.get("Default") {
            return p.clone();
        }
        drop(profiles);
        let fallback = ThemeProfile::default_named("Default");
        self.register_profile(fallback.clone());
        fallback
    }

    pub fn register_profile(&self, prof: ThemeProfile) {
        let mut order = self.profile_order.borrow_mut();
        let mut map = self.profiles.borrow_mut();
        if !map.contains_key(&prof.name) {
            order.push(prof.name.clone());
        }
        map.insert(prof.name.clone(), prof);
    }

    pub fn get_tab_data_at(&self, index: i32) -> Option<(adw::TabPage, Rc<RefCell<EditorTabData>>)> {
        if index < 0 || index >= self.tab_view.n_pages() {
            return None;
        }
        let page = self.tab_view.nth_page(index);
        let data = get_tab_data(&page)?;
        Some((page, data))
    }

    pub fn get_current_tab(&self) -> Option<(adw::TabPage, Rc<RefCell<EditorTabData>>)> {
        let page = self.tab_view.selected_page()?;
        let data = get_tab_data(&page)?;
        Some((page, data))
    }

    pub fn set_tab_dirty_state(
        &self,
        page: &adw::TabPage,
        data: &Rc<RefCell<EditorTabData>>,
        dirty: bool,
    ) {
        data.borrow_mut().dirty = dirty;
        let base = display_title(page);
        let desired_title = if dirty { format!("*{base}") } else { base };

        if page.title().as_str() != desired_title.as_str() {
            self.syncing_title.set(true);
            page.set_title(&desired_title);
            self.syncing_title.set(false);
        }

        // Bind unsaved highlight directly to the AdwTabPage via needs-attention.
        page.set_needs_attention(dirty);
        page.set_indicator_tooltip(if dirty { "Unsaved changes" } else { "" });
    }

    pub fn has_any_dirty_tab(&self) -> bool {
        (0..self.tab_view.n_pages())
            .any(|i| self.get_tab_data_at(i).is_some_and(|(_, data)| data.borrow().dirty))
    }

    pub fn get_active_ext(&self) -> String {
        if let Some((_, data)) = self.get_current_tab()
            && let Some(ref f) = data.borrow().file
            && let Some(base) = f.basename()
        {
            let ext = get_extension(&base.to_string_lossy()).to_lowercase();
            if !ext.is_empty() {
                return ext;
            }
        }
        "c".to_string()
    }

    pub fn get_cmd(&self, section: &str, action: &str) -> Option<String> {
        self.build_cmds
            .borrow()
            .get(section)
            .and_then(|sec| sec.get(action))
            .cloned()
    }

    pub fn set_cmd(&self, section: &str, action: &str, cmd: &str) {
        self.build_cmds
            .borrow_mut()
            .entry(section.to_string())
            .or_default()
            .insert(action.to_string(), cmd.to_string());
    }

    pub fn refresh_inline_command_bar(&self) {
        self.syncing_entries.set(true);
        let ext = self.get_active_ext();
        self.active_lang_label.set_label(&format!("Target: .{ext}"));
        self.compile_entry
            .set_text(&self.get_cmd(&ext, "compile").unwrap_or_default());
        self.run_entry
            .set_text(&self.get_cmd(&ext, "run").unwrap_or_default());
        self.make_entry.set_text(
            &self
                .get_cmd("global", "make")
                .unwrap_or_else(|| default_make_command().to_string()),
        );
        self.syncing_entries.set(false);
    }

    pub fn apply_inline_entries(self: &Rc<Self>) {
        if self.syncing_entries.get() {
            return;
        }
        let ext = self.get_active_ext();
        self.set_cmd(&ext, "compile", &self.compile_entry.text());
        self.set_cmd(&ext, "run", &self.run_entry.text());

        let make_val = self.make_entry.text().trim().to_string();
        self.set_cmd(
            "global",
            "make",
            if make_val.is_empty() {
                default_make_command()
            } else {
                &make_val
            },
        );
        self.schedule_save_commands();
    }

    pub fn select_bottom_tab(&self, name: &str) {
        #[cfg(not(feature = "vte"))]
        let name = if name == "terminal" { "compiler" } else { name };
        self.bottom_stack.set_visible_child_name(name);

        self.syncing_bottom_tabs.set(true);
        #[cfg(feature = "vte")]
        let tabs: [(&gtk::ToggleButton, &str); 3] = [
            (&self.status_tab_btn, "status"),
            (&self.compiler_tab_btn, "compiler"),
            (&self.terminal_tab_btn, "terminal"),
        ];
        #[cfg(not(feature = "vte"))]
        let tabs: [(&gtk::ToggleButton, &str); 2] = [
            (&self.status_tab_btn, "status"),
            (&self.compiler_tab_btn, "compiler"),
        ];

        for (btn, tab_name) in tabs {
            let active = name == tab_name;
            btn.set_active(active);
            if active {
                btn.add_css_class("bottom-tab-active");
            } else {
                btn.remove_css_class("bottom-tab-active");
            }
        }
        self.syncing_bottom_tabs.set(false);
    }

    pub fn ensure_compiler_error_tag(&self) -> gtk::TextTag {
        if let Some(tag) = self.compiler_error_tag.borrow().as_ref() {
            return tag.clone();
        }
        let tag = gtk::TextTag::builder()
            .name("compile-error")
            .foreground_rgba(&gdk::RGBA::new(1.0, 0.42, 0.45, 1.0))
            .background_rgba(&gdk::RGBA::new(0.24, 0.07, 0.09, 1.0))
            .weight(700)
            .build();
        self.compiler_buffer.tag_table().add(&tag);
        *self.compiler_error_tag.borrow_mut() = Some(tag.clone());
        tag
    }

    /// Appends (text, is_error) lines in one go: a single scroll and a single trim,
    /// instead of one layout pass per line for large compiler output.
    fn append_log_lines<'a>(
        &self,
        buf: &gtk::TextBuffer,
        view: &gtk::TextView,
        lines: impl IntoIterator<Item = (&'a str, bool)>,
    ) {
        let error_tag = (buf == &self.compiler_buffer).then(|| self.ensure_compiler_error_tag());

        for (text, is_error) in lines {
            let mut end_iter = buf.end_iter();
            let start_offset = end_iter.offset();
            buf.insert(&mut end_iter, text);
            if !text.ends_with('\n') {
                buf.insert(&mut end_iter, "\n");
            }
            if is_error && let Some(ref tag) = error_tag {
                let start_iter = buf.iter_at_offset(start_offset);
                buf.apply_tag(tag, &start_iter, &buf.end_iter());
            }
        }

        let total = buf.line_count();
        if total > MAX_LOG_LINES
            && let Some(mut cut) = buf.iter_at_line(total - MAX_LOG_LINES)
        {
            buf.delete(&mut buf.start_iter(), &mut cut);
        }

        let mut scroll_end = buf.end_iter();
        view.scroll_to_iter(&mut scroll_end, 0.0, false, 0.0, 0.0);
    }

    pub fn clear_log_buffers(&self) {
        self.status_buffer.set_text("");
        self.compiler_buffer.set_text("");
    }

    pub fn append_status(&self, msg: &str) {
        let stamp = glib::DateTime::now_local()
            .and_then(|dt| dt.format("%H:%M:%S"))
            .map(|s| s.to_string())
            .unwrap_or_else(|_| "00:00:00".to_string());
        let line = format!("[{stamp}] {msg}");
        self.append_log_lines(&self.status_buffer, &self.status_view, [(line.as_str(), false)]);
    }

    pub fn append_compiler(&self, msg: &str, force_error: bool) {
        let is_blank_msg = msg.trim().is_empty();
        let lines: Vec<(&str, bool)> = msg
            .split('\n')
            .filter(|line| !(line.is_empty() && is_blank_msg))
            .map(|line| (line, force_error || line_looks_like_error(line)))
            .collect();
        self.append_log_lines(&self.compiler_buffer, &self.compiler_view, lines);
    }

    pub fn show_status_dialog(&self, heading: &str, body: &str) {
        let clean = sanitize_output_text(body);
        let dialog = adw::AlertDialog::new(Some(heading), Some(&clean));
        dialog.add_response("ok", "OK");
        dialog.set_default_response(Some("ok"));
        dialog.set_close_response("ok");
        dialog.present(Some(&self.window));
    }

    pub fn ensure_editor_error_line_tag(&self, buf: &gtk::TextBuffer) -> gtk::TextTag {
        if let Some(tag) = buf.tag_table().lookup("editor-error-line") {
            return tag;
        }
        let fg = gdk::RGBA::new(1.0, 0.55, 0.58, 1.0);
        let bg = gdk::RGBA::new(0.88, 0.11, 0.14, 0.14);
        let tag = gtk::TextTag::builder()
            .name("editor-error-line")
            .foreground_rgba(&fg)
            .background_rgba(&bg)
            .build();
        buf.tag_table().add(&tag);
        tag
    }

    pub fn clear_error_highlights_all_tabs(&self) {
        for i in 0..self.tab_view.n_pages() {
            let Some((_, data)) = self.get_tab_data_at(i) else {
                continue;
            };
            let mut d = data.borrow_mut();
            let tag = d.buffer.tag_table().lookup("editor-error-line");
            if tag.is_none() && d.error_lines.is_empty() {
                continue;
            }
            if let Some(tag) = tag {
                let (start, end) = d.buffer.bounds();
                d.buffer.remove_tag(&tag, &start, &end);
            }
            d.error_lines.clear();
            d.gutter_renderer.set_error_lines(HashSet::new());
            d.view.queue_draw();
        }
    }

    pub fn highlight_error_line_in_editor(&self, file_path: Option<&str>, one_based_line: i32) {
        if one_based_line <= 0 {
            return;
        }
        let line_idx = one_based_line - 1;
        let n = self.tab_view.n_pages();
        let selected_page = self.tab_view.selected_page();

        for i in 0..n {
            let Some((page, data)) = self.get_tab_data_at(i) else {
                continue;
            };
            let tab_path = data
                .borrow()
                .file
                .as_ref()
                .and_then(|f| f.path())
                .map(|p| p.to_string_lossy().to_string());

            let matches_file = match file_path {
                None | Some("") => selected_page.as_ref() == Some(&page),
                Some(fp) => tab_path.as_deref().is_some_and(|tp| {
                    tp == fp
                        || Path::new(tp).file_name().is_some()
                            && Path::new(tp).file_name() == Path::new(fp).file_name()
                }),
            };

            if !matches_file {
                continue;
            }

            let mut d = data.borrow_mut();
            let total_lines = d.buffer.line_count();
            if line_idx >= total_lines {
                continue;
            }

            if let Some(line_start) = d.buffer.iter_at_line(line_idx) {
                let mut line_end = line_start;
                if !line_end.ends_line() && !line_end.forward_to_line_end() {
                    line_end = d.buffer.end_iter();
                }
                let tag = self.ensure_editor_error_line_tag(d.buffer.upcast_ref());
                d.buffer.apply_tag(&tag, &line_start, &line_end);
                d.error_lines.insert(line_idx);
                let err_lines = d.error_lines.clone();
                d.gutter_renderer.set_error_lines(err_lines);
                d.view.queue_draw();
            }
        }
    }

    pub fn update_selected_gutter_lines(&self, data: &Rc<RefCell<EditorTabData>>) {
        // Immutable borrows only: this runs from buffer signals (changed, mark-set) that
        // can fire while a caller still holds a borrow of the tab data.
        let (start_line, end_line, renderer, view) = {
            let d = data.borrow();
            let (start_line, end_line) =
                if let Some((sel_start, sel_end)) = d.buffer.selection_bounds() {
                    let last = sel_end.line();
                    let last = if sel_end.starts_line() && last > sel_start.line() {
                        last - 1
                    } else {
                        last
                    };
                    (sel_start.line(), last)
                } else {
                    let line = d.buffer.iter_at_mark(&d.buffer.get_insert()).line();
                    (line, line)
                };
            if d.selected_line_start == start_line && d.selected_line_end == end_line {
                return;
            }
            (start_line, end_line, d.gutter_renderer.clone(), d.view.clone())
        };

        renderer.set_selected_lines(start_line, end_line);
        view.queue_draw();

        // Best-effort cache. If we were called re-entrantly the write is skipped; the
        // renderer de-duplicates on its own, so the only cost is one extra redraw.
        if let Ok(mut d) = data.try_borrow_mut() {
            d.selected_line_start = start_line;
            d.selected_line_end = end_line;
        }
    }

    /// Adds or updates the label on a line and refreshes everything that shows it.
    pub fn set_line_label(
        &self,
        data: &Rc<RefCell<EditorTabData>>,
        line_idx: i32,
        name: String,
        description: String,
    ) {
        let mut d = data.borrow_mut();
        d.set_label_for_line(line_idx, name, description);
        self.after_line_labels_changed(&mut d);
    }

    pub fn remove_line_label(&self, data: &Rc<RefCell<EditorTabData>>, line_idx: i32) {
        let mut d = data.borrow_mut();
        d.remove_label_for_line(line_idx);
        self.after_line_labels_changed(&mut d);
    }

    fn after_line_labels_changed(&self, d: &mut EditorTabData) {
        let label_lines = d.label_lines_set();
        d.gutter_renderer.set_label_lines(label_lines);
        let selected = self.tab_view.selected_page();
        self.sync_tab_labels_to_store(d, selected.as_ref());
        d.view.queue_draw();
    }

    pub fn sync_tab_labels_to_store(&self, data: &EditorTabData, page: Option<&adw::TabPage>) {
        let selected = self.tab_view.selected_page();
        let key = tab_storage_key(data, page.or(selected.as_ref()));
        let mut map = self.saved_labels_by_key.borrow_mut();
        if data.line_labels.is_empty() {
            map.remove(&key);
        } else {
            map.insert(key, data.line_labels.clone());
        }
    }

    pub fn apply_saved_labels_to_tab(&self, data: &Rc<RefCell<EditorTabData>>, page: &adw::TabPage) {
        let key = tab_storage_key(&data.borrow(), Some(page));
        let stored = {
            let map = self.saved_labels_by_key.borrow();
            map.get(&key).cloned().or_else(|| {
                if data.borrow().file.is_none() {
                    let raw = clean_tab_title(&page.title());
                    map.get(&format!("tab:{raw}")).cloned()
                } else {
                    None
                }
            })
        };

        if let Some(items) = stored {
            let mut d = data.borrow_mut();
            d.line_labels = items;
            let set = d.label_lines_set();
            d.gutter_renderer.set_label_lines(set);
            d.view.queue_draw();
        }
    }

    pub fn save_user_line_labels_now(&self) {
        let n = self.tab_view.n_pages();
        for i in 0..n {
            if let Some((p, data)) = self.get_tab_data_at(i) {
                self.sync_tab_labels_to_store(&data.borrow(), Some(&p));
            }
        }
        save_user_line_labels(
            &self.paths.labels_path,
            &self.saved_labels_by_key.borrow(),
            &mut self.last_labels_snapshot.borrow_mut(),
        );
    }

    pub fn save_user_commands_now(&self) {
        save_user_commands(
            &self.paths.commands_path,
            &self.build_cmds.borrow(),
            &mut self.last_cmds_snapshot.borrow_mut(),
        );
    }

    pub fn save_user_profiles_now(&self) {
        save_user_profiles(
            &self.paths.profiles_path,
            &self.profiles.borrow(),
            &self.profile_order.borrow(),
            &self.active_profile_name.borrow(),
            &mut self.last_profiles_snapshot.borrow_mut(),
        );
    }

    pub fn save_session_now(&self) {
        if self.restoring_session.get() {
            return;
        }
        let mut out = String::new();
        let selected_page = self.tab_view.selected_page();
        let mut active_index = 0usize;
        let mut saved_count = 0usize;

        let n = self.tab_view.n_pages();
        for i in 0..n {
            if let Some((page, data)) = self.get_tab_data_at(i)
                && let Some(ref file) = data.borrow().file
                && let Some(path) = file.path()
            {
                let p_str = path.to_string_lossy();
                if !p_str.is_empty() {
                    if selected_page.as_ref() == Some(&page) {
                        active_index = saved_count;
                    }
                    out.push_str(&format!("file={p_str}\n"));
                    saved_count += 1;
                }
            }
        }
        out.push_str(&format!("active={active_index}\n"));

        if self.last_session_snapshot.borrow().as_deref() == Some(out.as_str()) {
            return;
        }

        if let Some(parent) = self.paths.session_path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        match fs::write(&self.paths.session_path, &out) {
            Ok(()) => *self.last_session_snapshot.borrow_mut() = Some(out),
            Err(err) => eprintln!("Warning: Failed to save session: {err}"),
        }
    }

    fn schedule_debounced(
        self: &Rc<Self>,
        slot: fn(&AppState) -> &RefCell<Option<glib::SourceId>>,
        delay_ms: u64,
        action: fn(&AppState),
    ) {
        cancel_source(slot(self));
        let weak = Rc::downgrade(self);
        let delay = std::time::Duration::from_millis(delay_ms);
        let id = glib::timeout_add_local_once(delay, move || {
            if let Some(s) = weak.upgrade() {
                *slot(&s).borrow_mut() = None;
                action(&s);
            }
        });
        *slot(self).borrow_mut() = Some(id);
    }

    pub fn schedule_save_session(self: &Rc<Self>) {
        if self.restoring_session.get() || self.closing_tab.get() {
            return;
        }
        self.schedule_debounced(|s| &s.save_session_timeout, 150, AppState::save_session_now);
    }

    pub fn schedule_save_commands(self: &Rc<Self>) {
        self.schedule_debounced(|s| &s.save_cmds_timeout, 250, AppState::save_user_commands_now);
    }

    pub fn schedule_save_profiles(self: &Rc<Self>) {
        self.schedule_debounced(|s| &s.save_profiles_timeout, 200, AppState::save_user_profiles_now);
    }

    pub fn schedule_save_line_labels(self: &Rc<Self>) {
        self.schedule_debounced(
            |s| &s.save_labels_timeout,
            150,
            AppState::save_user_line_labels_now,
        );
    }

    pub fn schedule_apply_active_profile(self: &Rc<Self>) {
        if self.apply_profile_idle.borrow().is_some() {
            return;
        }
        let weak = Rc::downgrade(self);
        let id = glib::idle_add_local_once(move || {
            if let Some(s) = weak.upgrade() {
                *s.apply_profile_idle.borrow_mut() = None;
                s.apply_active_profile_now();
            }
        });
        *self.apply_profile_idle.borrow_mut() = Some(id);
    }

    pub fn flush_pending_saves(&self) {
        for slot in [
            &self.save_session_timeout,
            &self.save_cmds_timeout,
            &self.save_profiles_timeout,
            &self.save_labels_timeout,
        ] {
            cancel_source(slot);
        }
        self.save_session_now();
        self.save_user_commands_now();
        self.save_user_profiles_now();
        self.save_user_line_labels_now();
    }

    pub fn apply_active_profile_now(&self) {
        if self.applying_profile.get() {
            return;
        }
        self.applying_profile.set(true);

        let prof = self.active_profile();
        let style_mgr = adw::StyleManager::default();
        let desired_scheme = app_color_scheme(&prof.app_theme);
        if style_mgr.color_scheme() != desired_scheme {
            style_mgr.set_color_scheme(desired_scheme);
        }
        let dark = effective_dark(&prof.app_theme);

        let auto_scheme = prof.style_scheme == "auto" || prof.style_scheme.is_empty();
        {
            let mut providers = self.theme_providers.borrow_mut();
            providers.apply_vscode_css(dark, &prof.terminal_theme, auto_scheme);
            providers.apply_editor_font(&prof.editor_font);
        }

        let was_visible = self.file_sidebar.is_visible();
        self.file_sidebar.set_visible(prof.file_manager_enabled);
        if prof.file_manager_enabled && !was_visible {
            self.sync_sidebar_split_ratio(false);
        }

        let scheme = resolve_style_scheme(&self.scheme_mgr, &prof, dark);
        *self.cached_scheme.borrow_mut() = scheme.clone();

        let n = self.tab_view.n_pages();
        for i in 0..n {
            if let Some((_, data)) = self.get_tab_data_at(i) {
                let d = data.borrow();
                if let Some(ref s) = scheme
                    && d.buffer.style_scheme().as_ref() != Some(s)
                {
                    d.buffer.set_style_scheme(Some(s));
                }
                d.view.set_tab_width(prof.tab_width.clamp(2, 8) as u32);
                d.view.set_show_line_numbers(prof.show_line_numbers);
                d.view.set_monospace(true);
                d.view.queue_draw();
            }
        }

        #[cfg(feature = "vte")]
        crate::themes::apply_terminal_profile(&self.terminal, &prof);

        self.applying_profile.set(false);
    }

    pub fn effective_width(&self) -> i32 {
        let alloc_w = self.main_paned.width();
        if alloc_w > 0 {
            return alloc_w;
        }
        let win_w = self.window.width();
        if win_w > 0 {
            win_w
        } else {
            self.window.default_width()
        }
    }

    pub fn effective_height(&self) -> i32 {
        let alloc_h = self.editor_paned.height();
        if alloc_h > 0 {
            return alloc_h;
        }
        let win_h = self.window.height();
        if win_h > 0 {
            win_h
        } else {
            self.window.default_height()
        }
    }

    pub fn sync_sidebar_split_ratio(&self, force: bool) {
        if !self.file_sidebar.is_visible() {
            return;
        }
        if self.user_adjusted_sidebar_split.get() && !force {
            return;
        }
        let w = self.effective_width();
        let max_pos = (w - 320).max(200);
        let target_pos = ((w as f64 * 0.20) as i32).clamp(160, max_pos);

        self.syncing_sidebar_position.set(true);
        self.main_paned.set_position(target_pos);
        self.syncing_sidebar_position.set(false);
    }

    pub fn apply_startup_splits(&self, force_sidebar: bool) {
        if self.file_sidebar.is_visible() {
            self.sync_sidebar_split_ratio(force_sidebar);
        }
        if !self.initial_layout_applied.get() {
            let h = self.effective_height();
            let max_pos = (h - 130).max(320);
            let target_pos = ((h as f64 * 0.78) as i32).clamp(260, max_pos);
            self.editor_paned.set_position(target_pos);
            self.initial_layout_applied.set(true);
        }
    }

    pub fn set_search_no_match(&self, no_match: bool) {
        if no_match {
            self.search_entry.add_css_class("search-no-match");
        } else {
            self.search_entry.remove_css_class("search-no-match");
        }
    }

    pub fn go_to_search_match(&self, backward: bool, from_current_pos: bool, log_jump: bool) {
        let Some((_, data)) = self.get_current_tab() else {
            return;
        };
        let needle = self.search_entry.text();
        if needle.is_empty() {
            self.set_search_no_match(false);
            return;
        }

        // Clone the handles so no RefCell borrow is held while we move the cursor.
        let (buffer, view) = {
            let d = data.borrow();
            (d.buffer.clone(), d.view.clone())
        };
        let (start_iter, end_iter) = buffer.bounds();
        let sel = buffer.selection_bounds();
        let cursor_iter = buffer.iter_at_mark(&buffer.get_insert());

        let (primary_from, wrap_from) = if !backward {
            let p = if from_current_pos {
                sel.map(|(_, e)| e).unwrap_or(cursor_iter)
            } else {
                start_iter
            };
            (p, start_iter)
        } else {
            let p = if from_current_pos {
                sel.map(|(s, _)| s).unwrap_or(cursor_iter)
            } else {
                end_iter
            };
            (p, end_iter)
        };

        let flags = gtk::TextSearchFlags::CASE_INSENSITIVE;
        let mut found = if backward {
            primary_from.backward_search(&needle, flags, None)
        } else {
            primary_from.forward_search(&needle, flags, None)
        };

        if found.is_none() && primary_from != wrap_from {
            found = if backward {
                wrap_from.backward_search(&needle, flags, None)
            } else {
                wrap_from.forward_search(&needle, flags, None)
            };
        }

        let Some((match_start, match_end)) = found else {
            self.set_search_no_match(true);
            if log_jump {
                self.append_status(&format!("No match for \"{needle}\""));
            }
            return;
        };

        self.set_search_no_match(false);
        let mut line_start = buffer
            .iter_at_line(match_start.line())
            .unwrap_or(match_start);
        buffer.place_cursor(&line_start);
        buffer.select_range(&match_start, &match_end);
        view.scroll_to_iter(&mut line_start, 0.2, true, 0.0, 0.2);

        if log_jump {
            self.append_status(&format!(
                "Jumped to line {} for \"{needle}\"",
                match_start.line() + 1
            ));
        }
    }

    pub fn hide_token_popover(&self) {
        if let Some((ref pop, _)) = *self.token_popover.borrow()
            && pop.is_visible()
        {
            pop.popdown();
        }
    }

    pub fn detach_token_popover_if_parent(&self, view_widget: &gtk::Widget) {
        let should_detach = self
            .token_popover
            .borrow()
            .as_ref()
            .is_some_and(|(pop, _)| pop.parent().as_ref() == Some(view_widget));
        if should_detach {
            self.hide_token_popover();
            if let Some((pop, _)) = self.token_popover.borrow_mut().take() {
                pop.unparent();
            }
        }
    }

    pub fn cleanup_and_exit(&self) {
        cancel_source(&self.apply_profile_idle);
        cancel_source(&self.token_suggest_idle);
        if let Some((pop, _)) = self.token_popover.borrow_mut().take() {
            if pop.is_visible() {
                pop.popdown();
            }
            pop.unparent();
        }
        self.flush_pending_saves();
        self.clear_log_buffers();
    }
}
