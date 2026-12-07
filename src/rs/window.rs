use std::cell::{Cell, RefCell};
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use adw::prelude::*;
use sourceview5::prelude::*;

use crate::config::{ConfigPaths, default_make_command};
use crate::dialogs::{
    open_edit_line_label_dialog, open_line_label_dialog, open_new_file_dialog,
    open_theme_profiles_dialog,
};
use crate::editor_view::RookieGutterRenderer;
use crate::models::{
    EditorTabData, attach_tab_data, build_starter_content, clean_tab_title, find_format_for_path,
    get_extension, get_tab_data, strip_extension,
};
use crate::runner::{extract_error_locations, sanitize_output_text};
use crate::snippets::{
    get_closing_pair, get_completed_token_text, get_line_leading_indent, get_matching_tokens,
    get_token_cursor_char_offset, get_word_prefix_at_cursor, is_closing_char, is_ident_char,
    try_expand_pair_newline, try_expand_snippet, try_remove_empty_pair,
};
use crate::state::{AppState, display_title};
use crate::themes::ThemeProviders;

pub fn build_window(app: &adw::Application, restore_session_flag: bool) -> Rc<AppState> {
    let paths = ConfigPaths::new();
    let (
        build_cmds,
        profiles,
        profile_order,
        active_profile_name,
        saved_labels,
        last_cmds_snap,
        last_profiles_snap,
    ) = AppState::init_configs(&paths);

    let lang_mgr = sourceview5::LanguageManager::default();
    let scheme_mgr = sourceview5::StyleSchemeManager::default();
    let theme_providers = ThemeProviders::new();

    let wc_provider = gtk::CssProvider::new();
    wc_provider.load_from_string(
        r#"
        headerbar windowcontrols {
            padding: 0 4px;
        }
        headerbar windowcontrols button {
            min-width: 14px;
            min-height: 14px;
            padding: 0;
            margin: 0 4px;
            border-radius: 50%;
            border: none;
            box-shadow: none;
            outline: none;
            background-image: none;
        }
        headerbar windowcontrols button > * {
            opacity: 0;
            -gtk-icon-size: 1px;
            min-width: 0;
            min-height: 0;
            margin: 0;
            padding: 0;
        }
        headerbar windowcontrols button.minimize {
            background-color: #e5b537;
        }
        headerbar windowcontrols button.minimize:hover {
            background-color: #f0c243;
        }
        headerbar windowcontrols button.maximize {
            background-color: #82c341;
        }
        headerbar windowcontrols button.maximize:hover {
            background-color: #91d14f;
        }
        headerbar windowcontrols button.close {
            background-color: #df584c;
        }
        headerbar windowcontrols button.close:hover {
            background-color: #eb675b;
        }
        headerbar {
            min-height: 34px;
        }
        headerbar button:not(.minimize):not(.maximize):not(.close),
        headerbar entry,
        headerbar searchentry {
            min-height: 22px;
            padding-top: 2px;
            padding-bottom: 2px;
            font-size: 0.9em;
        }
        headerbar button:not(.minimize):not(.maximize):not(.close) {
            min-width: 22px;
            padding-left: 9px;
            padding-right: 9px;
        }
        headerbar button.image-button:not(.minimize):not(.maximize):not(.close) {
            padding-left: 5px;
            padding-right: 5px;
        }
        paned > separator {
            background-color: alpha(currentColor, 0.12);
            transition: background-color 120ms;
        }
        paned > separator.wide {
            min-width: 8px;
            min-height: 8px;
            background-clip: content-box;
        }
        paned > separator:hover,
        paned > separator:active {
            background-color: @accent_bg_color;
        }
        window:backdrop headerbar windowcontrols button.minimize,
        window:backdrop headerbar windowcontrols button.maximize,
        window:backdrop headerbar windowcontrols button.close {
            background-color: alpha(currentColor, 0.25);
        }
        "#,
    );
    if let Some(display) = gdk::Display::default() {
        gtk::style_context_add_provider_for_display(
            &display,
            &wc_provider,
            gtk::STYLE_PROVIDER_PRIORITY_USER,
        );
    }

    let window = adw::ApplicationWindow::builder()
        .application(app)
        .icon_name("com.rizzyed.rookieide")
        .default_width(1200)
        .default_height(780)
        .build();

    let main_box = gtk::Box::new(gtk::Orientation::Vertical, 0);
    window.set_content(Some(&main_box));

    let header = adw::HeaderBar::new();
    let title_widget = adw::WindowTitle::new("Untitled", "Unsaved buffer");
    header.set_title_widget(Some(&title_widget));
    main_box.append(&header);

    // Prevent headerbar vertical stretch from making circular windowcontrols oblong
    header.connect_map(|h| {
        center_window_controls(h.upcast_ref());
    });

    let left_box = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(8)
        .valign(gtk::Align::Center)
        .build();

    let brand_label = gtk::Label::builder()
        .label("RookieIDE")
        .valign(gtk::Align::Center)
        .build();
    brand_label.add_css_class("heading");

    let file_box = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    file_box.add_css_class("linked");

    let new_btn = gtk::Button::with_label("New");
    new_btn.set_tooltip_text(Some("New File with Language Format (Ctrl+N)"));
    let open_btn = gtk::Button::with_label("Open");
    open_btn.set_tooltip_text(Some("Open File in Tab (Ctrl+O)"));
    let save_btn = gtk::Button::with_label("Save");
    save_btn.set_tooltip_text(Some("Save Active Tab (Ctrl+S)"));

    file_box.append(&new_btn);
    file_box.append(&open_btn);
    file_box.append(&save_btn);

    let search_entry = gtk::SearchEntry::builder()
        .placeholder_text("Find...")
        .tooltip_text("Search in active file (Ctrl+F: Focus, Enter: Next match, Shift+Enter: Previous)")
        .width_chars(14)
        .valign(gtk::Align::Center)
        .build();

    left_box.append(&brand_label);
    left_box.append(&file_box);
    left_box.append(&search_entry);
    header.pack_start(&left_box);

    let settings_btn = gtk::Button::from_icon_name("emblem-system-symbolic");
    settings_btn.set_tooltip_text(Some("Themes, Plugins & Profiles (Ctrl+,)"));
    header.pack_end(&settings_btn);

    let toggle_bar_btn = gtk::ToggleButton::with_label("Commands");
    toggle_bar_btn.set_tooltip_text(Some("Customize Compile, Make, and Run commands"));
    header.pack_end(&toggle_bar_btn);

    let build_box = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    build_box.add_css_class("linked");

    let compile_btn = gtk::Button::with_label("Compile");
    compile_btn.set_tooltip_text(Some("Compile (F8)"));
    let make_btn = gtk::Button::with_label("Make");
    make_btn.set_tooltip_text(Some("Make (F9)"));
    let run_btn = gtk::Button::from_icon_name("media-playback-start-symbolic");
    run_btn.set_tooltip_text(Some("Run (F5)"));
    run_btn.add_css_class("suggested-action");

    build_box.append(&compile_btn);
    build_box.append(&make_btn);
    build_box.append(&run_btn);
    header.pack_end(&build_box);

    let cmd_revealer = gtk::Revealer::builder()
        .transition_type(gtk::RevealerTransitionType::SlideDown)
        .reveal_child(false)
        .build();
    main_box.append(&cmd_revealer);

    let bar_frame = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(6)
        .margin_top(8)
        .margin_bottom(8)
        .margin_start(12)
        .margin_end(12)
        .build();
    cmd_revealer.set_child(Some(&bar_frame));

    let top_meta = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let active_lang_label = gtk::Label::builder()
        .label("Target: .c")
        .halign(gtk::Align::Start)
        .build();
    active_lang_label.add_css_class("heading");

    let hint_label = gtk::Label::builder()
        .label("Placeholders: %f (file), %e (name), %d (folder) — saves automatically")
        .halign(gtk::Align::End)
        .hexpand(true)
        .build();
    hint_label.add_css_class("dim-label");

    top_meta.append(&active_lang_label);
    top_meta.append(&hint_label);
    bar_frame.append(&top_meta);

    let entries_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    bar_frame.append(&entries_row);

    let compile_entry = gtk::Entry::builder()
        .placeholder_text("Compile command...")
        .hexpand(true)
        .build();
    let make_entry = gtk::Entry::builder()
        .placeholder_text("Make command...")
        .hexpand(true)
        .build();
    let run_entry = gtk::Entry::builder()
        .placeholder_text("Run command...")
        .hexpand(true)
        .build();

    entries_row.append(&gtk::Label::new(Some("Compile:")));
    entries_row.append(&compile_entry);
    entries_row.append(&gtk::Label::new(Some("Make:")));
    entries_row.append(&make_entry);
    entries_row.append(&gtk::Label::new(Some("Run:")));
    entries_row.append(&run_entry);

    let main_paned = gtk::Paned::builder()
        .orientation(gtk::Orientation::Horizontal)
        .vexpand(true)
        .hexpand(true)
        .position((1200.0 * 0.20) as i32)
        .build();
    main_paned.set_wide_handle(true);
    main_box.append(&main_paned);

    // Sidebar widgets
    let file_sidebar = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .vexpand(true)
        .width_request(160)
        .build();
    file_sidebar.add_css_class("fm-sidebar");

    let top_bar = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(4)
        .margin_top(6)
        .margin_bottom(6)
        .margin_start(8)
        .margin_end(6)
        .build();

    let fm_title = gtk::Label::builder()
        .label("PROJECT FILES")
        .xalign(0.0)
        .hexpand(true)
        .build();
    fm_title.add_css_class("heading");

    let up_btn = gtk::Button::from_icon_name("go-up-symbolic");
    up_btn.add_css_class("flat");
    up_btn.set_tooltip_text(Some("Parent Directory"));

    let new_fm_btn = gtk::Button::from_icon_name("document-new-symbolic");
    new_fm_btn.add_css_class("flat");
    new_fm_btn.set_tooltip_text(Some("New File in Current Directory"));

    let refresh_btn = gtk::Button::from_icon_name("view-refresh-symbolic");
    refresh_btn.add_css_class("flat");
    refresh_btn.set_tooltip_text(Some("Refresh Directory"));

    top_bar.append(&fm_title);
    top_bar.append(&up_btn);
    top_bar.append(&new_fm_btn);
    top_bar.append(&refresh_btn);

    let fm_dir_label = gtk::Label::builder()
        .label("~")
        .xalign(0.0)
        .ellipsize(pango::EllipsizeMode::Start)
        .margin_start(8)
        .margin_end(8)
        .margin_bottom(6)
        .build();
    fm_dir_label.add_css_class("dim-label");

    let fm_list_box = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .build();
    let fm_scroll = gtk::ScrolledWindow::builder()
        .vexpand(true)
        .hexpand(true)
        .child(&fm_list_box)
        .build();

    let sidebar_split = gtk::Paned::builder()
        .orientation(gtk::Orientation::Vertical)
        .vexpand(true)
        .hexpand(true)
        .start_child(&fm_scroll)
        .resize_start_child(true)
        .shrink_start_child(false)
        .build();

    let labels_section = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(4)
        .height_request(180)
        .margin_top(6)
        .margin_bottom(6)
        .margin_start(8)
        .margin_end(8)
        .build();

    let labels_header = gtk::Label::builder()
        .label("LINE LABELS")
        .xalign(0.0)
        .build();
    labels_header.add_css_class("heading");

    let add_row = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    let line_label_entry = gtk::Entry::builder()
        .placeholder_text("Label name...")
        .hexpand(true)
        .build();
    let add_label_btn = gtk::Button::with_label("Add");
    add_label_btn.add_css_class("suggested-action");
    add_row.append(&line_label_entry);
    add_row.append(&add_label_btn);

    let line_desc_entry = gtk::Entry::builder()
        .placeholder_text("Description (optional)...")
        .hexpand(true)
        .build();

    let line_labels_list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::Single)
        .build();
    let labels_scroll = gtk::ScrolledWindow::builder()
        .vexpand(true)
        .hexpand(true)
        .child(&line_labels_list)
        .build();

    labels_section.append(&labels_header);
    labels_section.append(&add_row);
    labels_section.append(&line_desc_entry);
    labels_section.append(&labels_scroll);

    sidebar_split.set_end_child(Some(&labels_section));
    sidebar_split.set_resize_end_child(false);
    sidebar_split.set_shrink_end_child(false);
    sidebar_split.set_wide_handle(true);
    sidebar_split.set_position(260);

    file_sidebar.append(&top_bar);
    file_sidebar.append(&fm_dir_label);
    file_sidebar.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    file_sidebar.append(&sidebar_split);

    main_paned.set_start_child(Some(&file_sidebar));
    main_paned.set_resize_start_child(false);
    main_paned.set_shrink_start_child(false);

    let editor_paned = gtk::Paned::builder()
        .orientation(gtk::Orientation::Vertical)
        .vexpand(true)
        .hexpand(true)
        .position((780.0 * 0.78) as i32)
        .build();
    editor_paned.set_wide_handle(true);
    main_paned.set_end_child(Some(&editor_paned));
    main_paned.set_resize_end_child(true);
    main_paned.set_shrink_end_child(false);

    let editor_area = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .vexpand(true)
        .hexpand(true)
        .build();

    let tab_view = adw::TabView::builder()
        .vexpand(true)
        .hexpand(true)
        .build();
    let tab_bar = adw::TabBar::builder()
        .autohide(false)
        .view(&tab_view)
        .build();

    let empty_editor_placeholder = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .vexpand(true)
        .hexpand(true)
        .build();

    let editor_stack = gtk::Stack::builder()
        .vexpand(true)
        .hexpand(true)
        .build();
    editor_stack.add_named(&empty_editor_placeholder, Some("empty"));
    editor_stack.add_named(&tab_view, Some("editor"));
    editor_stack.set_visible_child_name("empty");

    {
        let stack_c = editor_stack.clone();
        let tv_c = tab_view.clone();
        let sync_empty_view = move || {
            if tv_c.n_pages() == 0 {
                stack_c.set_visible_child_name("empty");
            } else {
                stack_c.set_visible_child_name("editor");
            }
        };
        let sync_attached = sync_empty_view.clone();
        tab_view.connect_page_attached(move |_, _, _| sync_attached());
        let sync_detached = sync_empty_view;
        tab_view.connect_page_detached(move |_, _, _| sync_detached());
    }

    editor_area.append(&tab_bar);
    editor_area.append(&editor_stack);
    editor_paned.set_start_child(Some(&editor_area));
    editor_paned.set_resize_start_child(true);
    editor_paned.set_shrink_start_child(false);

    let bottom_dock = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .height_request(110)
        .vexpand(true)
        .hexpand(true)
        .build();

    let top_tabs_bar = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(4)
        .hexpand(true)
        .build();
    top_tabs_bar.add_css_class("bottom-tab-strip");

    let status_tab_btn = create_bottom_tab_button("Status");
    let compiler_tab_btn = create_bottom_tab_button("Compiler");
    top_tabs_bar.append(&status_tab_btn);
    top_tabs_bar.append(&compiler_tab_btn);

    #[cfg(feature = "vte")]
    let terminal_tab_btn = {
        let btn = create_bottom_tab_button("Terminal (VTE)");
        top_tabs_bar.append(&btn);
        btn
    };

    let bottom_stack = gtk::Stack::builder()
        .vexpand(true)
        .hexpand(true)
        .build();

    let status_buffer = gtk::TextBuffer::new(None);
    let (status_page, status_view) = build_log_page(&status_buffer);
    bottom_stack.add_named(&status_page, Some("status"));

    let compiler_buffer = gtk::TextBuffer::new(None);
    let (compiler_page, compiler_view) = build_log_page(&compiler_buffer);
    bottom_stack.add_named(&compiler_page, Some("compiler"));

    #[cfg(feature = "vte")]
    let terminal = {
        let term = vte4::Terminal::builder()
            .vexpand(true)
            .hexpand(true)
            .build();
        let term_scroll = gtk::ScrolledWindow::builder()
            .vexpand(true)
            .hexpand(true)
            .child(&term)
            .build();
        bottom_stack.add_named(&term_scroll, Some("terminal"));
        term
    };

    bottom_dock.append(&top_tabs_bar);
    bottom_dock.append(&bottom_stack);
    editor_paned.set_end_child(Some(&bottom_dock));
    editor_paned.set_resize_end_child(false);
    editor_paned.set_shrink_end_child(false);

    let home_dir = glib::home_dir();
    let state = Rc::new(AppState {
        window,
        tab_view,
        title_widget,
        main_paned,
        editor_paned,
        file_sidebar,
        fm_dir_label,
        fm_list_box,
        current_fm_dir: RefCell::new(home_dir),
        last_fm_rendered_dir: RefCell::new(None),
        initial_layout_applied: Cell::new(false),
        user_adjusted_sidebar_split: Cell::new(false),
        syncing_sidebar_position: Cell::new(false),
        line_label_entry,
        line_desc_entry,
        line_labels_list,
        search_entry,
        bottom_stack,
        status_tab_btn,
        compiler_tab_btn,
        #[cfg(feature = "vte")]
        terminal_tab_btn,
        #[cfg(feature = "vte")]
        terminal,
        syncing_bottom_tabs: Cell::new(false),
        status_view,
        status_buffer,
        compiler_view,
        compiler_buffer,
        compiler_error_tag: RefCell::new(None),
        token_popover: RefCell::new(None),
        token_suggest_idle: RefCell::new(None),
        lang_mgr,
        scheme_mgr,
        cached_scheme: RefCell::new(None),
        theme_providers: RefCell::new(theme_providers),
        applying_profile: Cell::new(false),
        cmd_revealer,
        active_lang_label,
        compile_entry,
        make_entry,
        run_entry,
        syncing_entries: Cell::new(false),
        syncing_title: Cell::new(false),
        restoring_session: Cell::new(false),
        closing_tab: Cell::new(false),
        force_closing_window: Cell::new(false),
        save_session_timeout: RefCell::new(None),
        save_cmds_timeout: RefCell::new(None),
        save_profiles_timeout: RefCell::new(None),
        save_labels_timeout: RefCell::new(None),
        apply_profile_idle: RefCell::new(None),
        last_session_snapshot: RefCell::new(None),
        last_cmds_snapshot: RefCell::new(last_cmds_snap),
        last_profiles_snapshot: RefCell::new(last_profiles_snap),
        last_labels_snapshot: RefCell::new(None),
        build_cmds: RefCell::new(build_cmds),
        profiles: RefCell::new(profiles),
        profile_order: RefCell::new(profile_order),
        active_profile_name: RefCell::new(active_profile_name),
        saved_labels_by_key: RefCell::new(saved_labels),
        paths,
    });

    state.ensure_compiler_error_tag();
    state.select_bottom_tab("status");
    connect_ui_signals(&state, &new_btn, &open_btn, &save_btn, &settings_btn, &toggle_bar_btn, &compile_btn, &make_btn, &run_btn, &up_btn, &new_fm_btn, &refresh_btn, &add_label_btn);

    state.apply_active_profile_now();
    setup_shortcuts(&state);

    if restore_session_flag {
        restore_session(&state);
    }

    refresh_active_tab_state(&state);
    sync_file_manager_dir_from_active_tab(&state);

    #[cfg(feature = "vte")]
    start_shell(&state);

    let prof_name = state.active_profile_name.borrow().clone();
    state.append_status(&format!("RookieIDE ready (Profile: {prof_name})."));

    state
}

fn center_window_controls(widget: &gtk::Widget) {
    if widget.css_name() == "windowcontrols" {
        widget.set_valign(gtk::Align::Center);
        widget.set_vexpand(false);
        widget.set_hexpand(false);
        let mut btn = widget.first_child();
        while let Some(b) = btn {
            b.set_valign(gtk::Align::Center);
            b.set_halign(gtk::Align::Center);
            b.set_vexpand(false);
            b.set_hexpand(false);
            b.set_size_request(14, 14);
            if let Some(icon) = b.first_child() {
                icon.set_visible(false);
            }
            btn = b.next_sibling();
        }
        return;
    }

    let mut child = widget.first_child();
    while let Some(w) = child {
        center_window_controls(&w);
        child = w.next_sibling();
    }
}

fn create_bottom_tab_button(label: &str) -> gtk::ToggleButton {
    let btn = gtk::ToggleButton::with_label(label);
    btn.add_css_class("flat");
    btn.add_css_class("bottom-tab-btn");
    btn
}

fn build_log_page(buf: &gtk::TextBuffer) -> (gtk::Box, gtk::TextView) {
    let box_w = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .vexpand(true)
        .hexpand(true)
        .build();
    let view = gtk::TextView::builder()
        .buffer(buf)
        .editable(false)
        .cursor_visible(false)
        .monospace(true)
        .wrap_mode(gtk::WrapMode::WordChar)
        .vexpand(true)
        .hexpand(true)
        .build();
    view.add_css_class("rookie-log");

    let scroll = gtk::ScrolledWindow::builder()
        .vexpand(true)
        .hexpand(true)
        .child(&view)
        .build();
    box_w.append(&scroll);
    (box_w, view)
}

#[allow(clippy::too_many_arguments)]
fn connect_ui_signals(
    state: &Rc<AppState>,
    new_btn: &gtk::Button,
    open_btn: &gtk::Button,
    save_btn: &gtk::Button,
    settings_btn: &gtk::Button,
    toggle_bar_btn: &gtk::ToggleButton,
    compile_btn: &gtk::Button,
    make_btn: &gtk::Button,
    run_btn: &gtk::Button,
    up_btn: &gtk::Button,
    new_fm_btn: &gtk::Button,
    refresh_btn: &gtk::Button,
    add_label_btn: &gtk::Button,
) {
    {
        let s = Rc::clone(state);
        new_btn.connect_clicked(move |_| open_new_file_dialog(&s));
    }
    {
        let s = Rc::clone(state);
        open_btn.connect_clicked(move |_| on_open_clicked(&s));
    }
    {
        let s = Rc::clone(state);
        save_btn.connect_clicked(move |_| {
            save_current_tab(&s, true);
        });
    }
    {
        let s = Rc::clone(state);
        settings_btn.connect_clicked(move |_| open_theme_profiles_dialog(&s));
    }
    {
        let revealer = state.cmd_revealer.clone();
        toggle_bar_btn.connect_toggled(move |btn| {
            revealer.set_reveal_child(btn.is_active());
        });
    }
    {
        let s = Rc::clone(state);
        compile_btn.connect_clicked(move |_| run_action(&s, "compile"));
    }
    {
        let s = Rc::clone(state);
        make_btn.connect_clicked(move |_| run_action(&s, "make"));
    }
    {
        let s = Rc::clone(state);
        run_btn.connect_clicked(move |_| run_action(&s, "run"));
    }

    // Inline command entries
    for (entry, mode) in [
        (&state.compile_entry, "compile"),
        (&state.make_entry, "make"),
        (&state.run_entry, "run"),
    ] {
        {
            let s = Rc::clone(state);
            entry.connect_changed(move |_| s.apply_inline_entries());
        }
        {
            let s = Rc::clone(state);
            let mode_s = mode.to_string();
            entry.connect_activate(move |_| run_action(&s, &mode_s));
        }
    }

    // Search entry
    {
        let s = Rc::clone(state);
        state
            .search_entry
            .connect_search_changed(move |_| s.go_to_search_match(false, false, false));
    }
    {
        let s = Rc::clone(state);
        state
            .search_entry
            .connect_activate(move |_| s.go_to_search_match(false, true, true));
    }
    {
        let s = Rc::clone(state);
        state
            .search_entry
            .connect_previous_match(move |_| s.go_to_search_match(true, true, true));
    }
    {
        let s = Rc::clone(state);
        state
            .search_entry
            .connect_next_match(move |_| s.go_to_search_match(false, true, true));
    }

    // Bottom tabs
    {
        let s = Rc::clone(state);
        state.status_tab_btn.connect_toggled(move |_| {
            if !s.syncing_bottom_tabs.get() {
                s.select_bottom_tab("status");
            }
        });
    }
    {
        let s = Rc::clone(state);
        state.compiler_tab_btn.connect_toggled(move |_| {
            if !s.syncing_bottom_tabs.get() {
                s.select_bottom_tab("compiler");
            }
        });
    }
    #[cfg(feature = "vte")]
    {
        let s = Rc::clone(state);
        state.terminal_tab_btn.connect_toggled(move |_| {
            if !s.syncing_bottom_tabs.get() {
                s.select_bottom_tab("terminal");
            }
        });
    }

    // File manager buttons & list
    {
        let s = Rc::clone(state);
        up_btn.connect_clicked(move |_| {
            let parent_opt = s.current_fm_dir.borrow().parent().map(Path::to_path_buf);
            if let Some(parent) = parent_opt {
                *s.current_fm_dir.borrow_mut() = parent;
                refresh_file_manager(&s, true);
            }
        });
    }
    {
        let s = Rc::clone(state);
        new_fm_btn.connect_clicked(move |_| create_file_in_current_fm_dir(&s));
    }
    {
        let s = Rc::clone(state);
        refresh_btn.connect_clicked(move |_| refresh_file_manager(&s, true));
    }

    // Line labels controls
    {
        let s = Rc::clone(state);
        state
            .line_label_entry
            .connect_activate(move |_| add_current_line_label(&s));
    }
    {
        let s = Rc::clone(state);
        add_label_btn.connect_clicked(move |_| add_current_line_label(&s));
    }
    {
        let s = Rc::clone(state);
        state
            .line_desc_entry
            .connect_activate(move |_| add_current_line_label(&s));
    }
    {
        let s = Rc::clone(state);
        state.line_labels_list.connect_row_activated(move |_, row| {
            let line_idx = unsafe {
                row.data::<i32>("target-line")
                    .map(|p| *p.as_ref())
                    .unwrap_or(-1)
            };
            if line_idx >= 0 {
                jump_to_line_index(&s, line_idx);
            }
        });
    }

    // Paned split tracking
    {
        let s = Rc::clone(state);
        state.main_paned.connect_position_notify(move |_| {
            if s.initial_layout_applied.get()
                && !s.syncing_sidebar_position.get()
                && s.file_sidebar.is_visible()
            {
                s.user_adjusted_sidebar_split.set(true);
            }
        });
    }

    // TabView signals
    {
        let s = Rc::clone(state);
        state.tab_view.connect_create_window(move |_| {
            let app = s.window.application()?.downcast::<adw::Application>().ok()?;
            let new_win_state = build_window(&app, false);
            new_win_state.window.present();
            Some(new_win_state.tab_view.clone())
        });
    }
    {
        let s = Rc::clone(state);
        state.tab_view.connect_selected_page_notify(move |_| {
            s.hide_token_popover();
            if !s.restoring_session.get() && !s.closing_tab.get() {
                refresh_active_tab_state(&s);
                sync_file_manager_dir_from_active_tab(&s);
                if !s.search_entry.text().is_empty() {
                    s.go_to_search_match(false, false, false);
                } else {
                    s.set_search_no_match(false);
                }
                s.schedule_save_session();
            }
        });
    }
    {
        let s = Rc::clone(state);
        state.tab_view.connect_close_page(move |_, page| {
            match get_tab_data(page) {
                Some(data) if data.borrow().dirty => prompt_close_dirty_page(&s, page, &data),
                other => finalize_tab_close(&s, page, other),
            }
            glib::Propagation::Stop
        });
    }

    // System color scheme live updates
    {
        let s = Rc::clone(state);
        adw::StyleManager::default().connect_dark_notify(move |_| {
            if !s.applying_profile.get() {
                let prof = s.active_profile();
                if prof.app_theme == "system" || prof.style_scheme == "auto" {
                    s.apply_active_profile_now();
                }
            }
        });
    }

    // Map -> startup splits
    {
        let s = Rc::clone(state);
        state.window.connect_map(move |_| {
            let s_idle = Rc::clone(&s);
            glib::idle_add_local_once(move || {
                s_idle.apply_startup_splits(true);
            });
        });
    }

    // Close request -> dirty prompt
    {
        let s = Rc::clone(state);
        state.window.connect_close_request(move |_| {
            if !s.force_closing_window.get() && s.has_any_dirty_tab() {
                prompt_close_window_with_dirty_tabs(&s);
                return glib::Propagation::Stop;
            }
            s.cleanup_and_exit();
            glib::Propagation::Proceed
        });
    }
}

/* =========================================================================
 * Tabs & Dirty Close Prompts
 * ========================================================================= */

pub fn create_new_tab(
    state: &Rc<AppState>,
    file: Option<gio::File>,
    tab_title: &str,
    initial_text: &str,
) {
    let prof = state.active_profile();
    let buffer = sourceview5::Buffer::new(None);
    buffer.set_highlight_syntax(true);
    if let Some(ref scheme) = *state.cached_scheme.borrow() {
        buffer.set_style_scheme(Some(scheme));
    }
    buffer.set_language(state.lang_mgr.guess_language(Some(tab_title), None).as_ref());

    let view = sourceview5::View::with_buffer(&buffer);
    view.add_css_class("rookie-editor");
    view.set_show_line_numbers(prof.show_line_numbers);
    view.set_auto_indent(true);
    view.set_insert_spaces_instead_of_tabs(true);
    view.set_tab_width(prof.tab_width.clamp(2, 8) as u32);
    view.set_monospace(true);
    view.set_vexpand(true);
    view.set_hexpand(true);

    let gutter_renderer = RookieGutterRenderer::new();
    let left_gutter = sourceview5::prelude::ViewExt::gutter(&view, gtk::TextWindowType::Left);
    left_gutter.insert(&gutter_renderer, -10);

    let scroll = gtk::ScrolledWindow::builder().child(&view).build();

    let tab_data = Rc::new(RefCell::new(EditorTabData::new(
        file,
        buffer.clone(),
        view.clone(),
        gutter_renderer.clone(),
    )));
    attach_tab_data(&view, Rc::clone(&tab_data));

    attach_gutter_label_gesture(state, &tab_data);
    attach_autoclose_and_autofill(state, &tab_data);

    {
        let s = Rc::clone(state);
        let td = Rc::clone(&tab_data);
        let buf_ref = buffer.clone();
        buffer.connect_mark_set(move |_, _, mark| {
            if mark == &buf_ref.get_insert() || mark == &buf_ref.selection_bound() {
                s.update_selected_gutter_lines(&td);
            }
        });
    }

    let page = state.tab_view.append(&scroll);
    page.set_title(tab_title);
    page.set_live_thumbnail(true);
    attach_tab_data(&page, Rc::clone(&tab_data));
    state.apply_saved_labels_to_tab(&tab_data, &page);

    state.syncing_title.set(true);
    buffer.set_text(initial_text);
    buffer.set_modified(false);
    state.update_selected_gutter_lines(&tab_data);
    state.syncing_title.set(false);
    state.set_tab_dirty_state(&page, &tab_data, false);

    {
        let s = Rc::clone(state);
        let td = Rc::clone(&tab_data);
        buffer.connect_changed(move |_| s.update_selected_gutter_lines(&td));
    }
    {
        let s = Rc::clone(state);
        let td = Rc::clone(&tab_data);
        let p = page.clone();
        buffer.connect_modified_changed(move |buf| {
            if s.syncing_title.get() || s.restoring_session.get() {
                return;
            }
            s.set_tab_dirty_state(&p, &td, buf.is_modified());
        });
    }

    state.tab_view.set_selected_page(&page);
    if !state.restoring_session.get() {
        refresh_active_tab_state(state);
    }
}

pub fn refresh_active_tab_state(state: &Rc<AppState>) {
    let page = state.tab_view.selected_page();
    let tab_opt = state.get_current_tab();

    if let Some((ref p, ref data)) = tab_opt {
        let d = data.borrow();
        if let Some(ref f) = d.file {
            let base = file_basename(f, "Untitled");
            let parent = f
                .parent()
                .and_then(|par| par.path())
                .map(|path| path.to_string_lossy().to_string())
                .unwrap_or_default();
            state.title_widget.set_title(&base);
            state.title_widget.set_subtitle(&parent);
        } else {
            state.title_widget.set_title(&display_title(p));
            state.title_widget.set_subtitle("Unsaved buffer");
        }
        drop(d);
        state.update_selected_gutter_lines(data);
    } else if let Some(ref p) = page {
        let raw_title = clean_tab_title(&p.title());
        state.title_widget.set_title(&raw_title);
        state.title_widget.set_subtitle("Unsaved buffer");
    } else {
        state.title_widget.set_title("RookieIDE");
        state.title_widget.set_subtitle("No file open");
    }

    state.refresh_inline_command_bar();
    refresh_line_labels_list(state);
}

fn file_basename(file: &gio::File, fallback: &str) -> String {
    file.basename()
        .map(|b| b.to_string_lossy().to_string())
        .unwrap_or_else(|| fallback.to_string())
}

/// Logs and shows a file-dialog error, ignoring the user simply dismissing it.
fn report_dialog_error(state: &Rc<AppState>, kind: &str, err: &glib::Error) {
    if err.matches(gtk::DialogError::Dismissed) {
        return;
    }
    let msg = err.to_string();
    state.append_status(&format!("{kind} error: {msg}"));
    state.show_status_dialog(&format!("{kind} Error"), &msg);
}

fn unsaved_changes_dialog(heading: &str, body: &str) -> adw::AlertDialog {
    let dialog = adw::AlertDialog::new(Some(heading), Some(body));
    dialog.add_response("cancel", "Cancel");
    dialog.add_response("discard", "Discard");
    dialog.add_response("save", "Save");
    dialog.set_response_appearance("discard", adw::ResponseAppearance::Destructive);
    dialog.set_response_appearance("save", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("save"));
    dialog.set_close_response("cancel");
    dialog
}

fn finalize_tab_close(
    state: &Rc<AppState>,
    page: &adw::TabPage,
    data: Option<Rc<RefCell<EditorTabData>>>,
) {
    state.closing_tab.set(true);
    if let Some(ref td) = data {
        {
            let d = td.borrow();
            state.sync_tab_labels_to_store(&d, Some(page));
            state.detach_token_popover_if_parent(d.view.upcast_ref());
        }
        state.schedule_save_line_labels();
    }
    state.tab_view.close_page_finish(page, true);
    state.closing_tab.set(false);
    refresh_active_tab_state(state);
    state.schedule_save_session();
}

fn prompt_close_dirty_page(
    state: &Rc<AppState>,
    page: &adw::TabPage,
    data: &Rc<RefCell<EditorTabData>>,
) {
    let raw_title = display_title(page);
    let dialog = unsaved_changes_dialog(
        &format!("Save Changes to \"{raw_title}\"?"),
        "Your changes will be permanently lost if you don't save them before closing.",
    );

    let s = Rc::clone(state);
    let page_c = page.clone();
    let data_c = Rc::clone(data);
    let raw_title_c = raw_title.clone();

    dialog.connect_response(None, move |_, resp| {
        if resp == "discard" {
            s.set_tab_dirty_state(&page_c, &data_c, false);
            finalize_tab_close(&s, &page_c, Some(Rc::clone(&data_c)));
            return;
        }
        if resp == "save" {
            let has_file = data_c.borrow().file.is_some();
            if has_file {
                if write_tab_to_disk(&s, &page_c, &data_c, false) {
                    finalize_tab_close(&s, &page_c, Some(Rc::clone(&data_c)));
                } else {
                    s.tab_view.close_page_finish(&page_c, false);
                }
                return;
            }

            let save_dialog = gtk::FileDialog::builder()
                .initial_name(&raw_title_c)
                .build();
            let s_cb = Rc::clone(&s);
            let p_cb = page_c.clone();
            let d_cb = Rc::clone(&data_c);
            save_dialog.save(
                Some(&s.window),
                gio::Cancellable::NONE,
                move |res| match res {
                    Ok(chosen) => {
                        d_cb.borrow_mut().file = Some(chosen);
                        if write_tab_to_disk(&s_cb, &p_cb, &d_cb, false) {
                            finalize_tab_close(&s_cb, &p_cb, Some(Rc::clone(&d_cb)));
                        } else {
                            s_cb.tab_view.close_page_finish(&p_cb, false);
                        }
                    }
                    Err(err) => {
                        report_dialog_error(&s_cb, "Save", &err);
                        s_cb.tab_view.close_page_finish(&p_cb, false);
                    }
                },
            );
            return;
        }
        s.tab_view.close_page_finish(&page_c, false);
    });

    dialog.present(Some(&state.window));
}

fn save_next_dirty_or_close_window(state: &Rc<AppState>, start_index: i32) {
    let n = state.tab_view.n_pages();
    for i in start_index..n {
        let Some((page, data)) = state.get_tab_data_at(i) else {
            continue;
        };
        if !data.borrow().dirty {
            continue;
        }
        if data.borrow().file.is_some() {
            if !write_tab_to_disk(state, &page, &data, false) {
                return;
            }
        } else {
            state.tab_view.set_selected_page(&page);
            let raw_title = display_title(&page);
            let save_dialog = gtk::FileDialog::builder().initial_name(&raw_title).build();
            let s_cb = Rc::clone(state);
            let p_cb = page.clone();
            let d_cb = Rc::clone(&data);
            save_dialog.save(
                Some(&state.window),
                gio::Cancellable::NONE,
                move |res| match res {
                    Ok(chosen) => {
                        d_cb.borrow_mut().file = Some(chosen);
                        if write_tab_to_disk(&s_cb, &p_cb, &d_cb, false) {
                            save_next_dirty_or_close_window(&s_cb, i + 1);
                        }
                    }
                    Err(err) => {
                        report_dialog_error(&s_cb, "Save", &err);
                    }
                },
            );
            return;
        }
    }

    state.force_closing_window.set(true);
    state.window.close();
}

fn prompt_close_window_with_dirty_tabs(state: &Rc<AppState>) {
    let mut dirty_names = Vec::new();
    let n = state.tab_view.n_pages();
    for i in 0..n {
        if let Some((page, data)) = state.get_tab_data_at(i)
            && data.borrow().dirty
        {
            dirty_names.push(display_title(&page));
        }
    }

    let body = if dirty_names.len() == 1 {
        format!(
            "\"{}\" has unsaved changes. Do you want to save before leaving?",
            dirty_names[0]
        )
    } else {
        let mut list = String::from("The following files have unsaved changes:");
        for name in &dirty_names {
            list.push_str(&format!("\n• {name}"));
        }
        list
    };

    let dialog = unsaved_changes_dialog("Save Changes Before Leaving?", &body);

    let s = Rc::clone(state);
    dialog.connect_response(None, move |_, resp| {
        if resp == "discard" {
            s.force_closing_window.set(true);
            s.window.close();
        } else if resp == "save" {
            save_next_dirty_or_close_window(&s, 0);
        }
    });

    dialog.present(Some(&state.window));
}

/* =========================================================================
 * Line Labels & Gutter Gestures
 * ========================================================================= */

fn jump_to_line_index(state: &Rc<AppState>, line_index: i32) {
    let Some((_, data)) = state.get_current_tab() else {
        return;
    };
    if line_index < 0 {
        return;
    }
    let (buffer, view) = {
        let d = data.borrow();
        (d.buffer.clone(), d.view.clone())
    };
    let target = line_index.clamp(0, (buffer.line_count() - 1).max(0));
    if let Some(mut iter) = buffer.iter_at_line(target) {
        buffer.place_cursor(&iter);
        view.scroll_to_iter(&mut iter, 0.2, true, 0.0, 0.2);
    }
    state.update_selected_gutter_lines(&data);
    view.grab_focus();
}

fn add_current_line_label(state: &Rc<AppState>) {
    let Some((_, data)) = state.get_current_tab() else {
        return;
    };
    let mut typed_name = state.line_label_entry.text().trim().to_string();
    let typed_desc = state.line_desc_entry.text().trim().to_string();

    let buffer = data.borrow().buffer.clone();
    let line_idx = buffer.iter_at_mark(&buffer.get_insert()).line();
    if typed_name.is_empty() {
        typed_name = (line_idx + 1).to_string();
    }
    state.set_line_label(&data, line_idx, typed_name.clone(), typed_desc);

    state.line_label_entry.set_text("");
    state.line_desc_entry.set_text("");
    refresh_line_labels_list(state);
    state.schedule_save_line_labels();
    state.append_status(&format!(
        "Saved label \"{typed_name}\" at line {}.",
        line_idx + 1
    ));
}

pub fn refresh_line_labels_list(state: &Rc<AppState>) {
    while let Some(child) = state.line_labels_list.first_child() {
        state.line_labels_list.remove(&child);
    }

    let Some((_, data)) = state.get_current_tab() else {
        return;
    };
    let labels = data.borrow().line_labels.clone();

    for entry in labels {
        let target_line = entry.line_index;
        let row = gtk::ListBoxRow::new();
        let hbox = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(6)
            .margin_top(4)
            .margin_bottom(4)
            .margin_start(6)
            .margin_end(4)
            .build();

        let line_badge = gtk::Label::builder()
            .label(format!("L{}", entry.line_index + 1))
            .valign(gtk::Align::Start)
            .margin_top(2)
            .build();
        line_badge.add_css_class("caption");
        line_badge.add_css_class("dim-label");

        let text_vbox = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(1)
            .hexpand(true)
            .build();

        let name_lbl = gtk::Label::builder()
            .label(&entry.label)
            .xalign(0.0)
            .ellipsize(pango::EllipsizeMode::End)
            .build();
        name_lbl.add_css_class("heading");
        text_vbox.append(&name_lbl);

        if !entry.description.is_empty() {
            let desc_lbl = gtk::Label::builder()
                .label(&entry.description)
                .xalign(0.0)
                .ellipsize(pango::EllipsizeMode::End)
                .build();
            desc_lbl.add_css_class("caption");
            desc_lbl.add_css_class("dim-label");
            text_vbox.append(&desc_lbl);
            row.set_tooltip_text(Some(&format!(
                "Line {}: {} — {}",
                entry.line_index + 1,
                entry.label,
                entry.description
            )));
        } else {
            row.set_tooltip_text(Some(&format!(
                "Line {}: {}",
                entry.line_index + 1,
                entry.label
            )));
        }

        let edit_btn = gtk::Button::from_icon_name("document-edit-symbolic");
        edit_btn.add_css_class("flat");
        edit_btn.set_valign(gtk::Align::Center);
        edit_btn.set_tooltip_text(Some("Edit label name and description"));
        {
            let s = Rc::clone(state);
            let td = Rc::clone(&data);
            edit_btn.connect_clicked(move |_| {
                open_edit_line_label_dialog(&s, &td, target_line);
            });
        }

        let rm_btn = gtk::Button::from_icon_name("window-close-symbolic");
        rm_btn.add_css_class("flat");
        rm_btn.set_valign(gtk::Align::Center);
        rm_btn.set_tooltip_text(Some("Remove label"));
        {
            let s = Rc::clone(state);
            let td = Rc::clone(&data);
            rm_btn.connect_clicked(move |_| {
                s.remove_line_label(&td, target_line);
                refresh_line_labels_list(&s);
                s.schedule_save_line_labels();
            });
        }

        hbox.append(&line_badge);
        hbox.append(&text_vbox);
        hbox.append(&edit_btn);
        hbox.append(&rm_btn);
        row.set_child(Some(&hbox));
        unsafe {
            row.set_data("target-line", target_line);
        }
        state.line_labels_list.append(&row);
    }
}

fn attach_gutter_label_gesture(state: &Rc<AppState>, tab_data: &Rc<RefCell<EditorTabData>>) {
    let handle_click = {
        let s = Rc::clone(state);
        let td = Rc::clone(tab_data);
        Rc::new(move |line_idx: i32, btn: u32, n_press: i32| {
            if btn == gdk::BUTTON_SECONDARY || n_press >= 2 {
                open_line_label_dialog(&s, &td, line_idx);
            } else if btn == gdk::BUTTON_PRIMARY {
                let msg = td
                    .borrow()
                    .find_label_for_line(line_idx)
                    .filter(|e| !e.description.is_empty())
                    .map(|e| format!("Line {} [{}]: {}", line_idx + 1, e.label, e.description));
                if let Some(m) = msg {
                    s.append_status(&m);
                }
            }
        })
    };

    {
        let cb = Rc::clone(&handle_click);
        tab_data.borrow().gutter_renderer.set_on_activate(move |line, btn, n_press| {
            cb(line, btn, n_press);
        });
    }

    let click = gtk::GestureClick::builder().button(0).build();
    {
        let td = Rc::clone(tab_data);
        let cb = Rc::clone(&handle_click);
        click.connect_pressed(move |gesture, n_press, x, y| {
            let view = td.borrow().view.clone();
            let gutter_w =
                sourceview5::prelude::ViewExt::gutter(&view, gtk::TextWindowType::Left).width();
            if gutter_w <= 0 || x > gutter_w as f64 {
                return;
            }
            let (_, buf_y) =
                view.window_to_buffer_coords(gtk::TextWindowType::Widget, x as i32, y as i32);
            let (iter, _) = view.line_at_y(buf_y);
            let line_idx = iter.line();
            let btn = gesture.current_button();
            cb(line_idx, btn, n_press);
        });
    }
    tab_data.borrow().view.add_controller(click);
}

/* =========================================================================
 * Autoclose, Autofill & Token Suggestions
 * ========================================================================= */

fn schedule_token_suggestions(state: &Rc<AppState>, tab_data: &Rc<RefCell<EditorTabData>>) {
    if let Some(id) = state.token_suggest_idle.borrow_mut().take() {
        id.remove();
    }
    let s = Rc::clone(state);
    let td = Rc::clone(tab_data);
    let id = glib::idle_add_local_once(move || {
        *s.token_suggest_idle.borrow_mut() = None;
        update_token_suggestions(&s, &td);
    });
    *state.token_suggest_idle.borrow_mut() = Some(id);
}

fn ensure_token_popover(state: &Rc<AppState>, view: &sourceview5::View) {
    if state.token_popover.borrow().is_some() {
        return;
    }

    let pop = gtk::Popover::builder()
        .autohide(false)
        .has_arrow(false)
        .build();
    let list_box = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::Single)
        .build();

    {
        let s = Rc::clone(state);
        list_box.connect_row_activated(move |_, row| {
            let tok = unsafe {
                row.data::<String>("token-text")
                    .map(|p| p.as_ref().clone())
            };
            if let Some(t) = tok
                && !t.is_empty()
            {
                insert_suggested_token(&s, &t);
            }
        });
    }

    let scroll = gtk::ScrolledWindow::builder()
        .min_content_width(220)
        .max_content_height(180)
        .propagate_natural_height(true)
        .child(&list_box)
        .build();

    pop.set_child(Some(&scroll));
    pop.set_parent(view);
    *state.token_popover.borrow_mut() = Some((pop, list_box));
}

fn update_token_suggestions(state: &Rc<AppState>, tab_data: &Rc<RefCell<EditorTabData>>) {
    let (prefix, cursor_iter, view) = {
        let d = tab_data.borrow();
        let (_, cursor_iter, prefix) = get_word_prefix_at_cursor(d.buffer.upcast_ref());
        (prefix, cursor_iter, d.view.clone())
    };

    if prefix.is_empty() {
        state.hide_token_popover();
        return;
    }

    let ext = state.get_active_ext();
    let matches = get_matching_tokens(&prefix, &ext);
    if matches.is_empty() {
        state.hide_token_popover();
        return;
    }

    ensure_token_popover(state, &view);
    let pop_pair = state.token_popover.borrow().clone();
    let Some((pop, list_box)) = pop_pair else {
        return;
    };

    if pop.parent().as_ref() != Some(view.upcast_ref::<gtk::Widget>()) {
        pop.unparent();
        pop.set_parent(&view);
    }

    while let Some(child) = list_box.first_child() {
        list_box.remove(&child);
    }

    for tok in matches {
        let row = gtk::ListBoxRow::new();
        let lbl = gtk::Label::builder()
            .label(tok)
            .xalign(0.0)
            .margin_top(4)
            .margin_bottom(4)
            .margin_start(8)
            .margin_end(8)
            .build();
        row.set_child(Some(&lbl));
        unsafe {
            row.set_data("token-text", tok.to_string());
        }
        list_box.append(&row);
    }

    if let Some(first_row) = list_box.row_at_index(0) {
        list_box.select_row(Some(&first_row));
    }

    let rect = view.iter_location(&cursor_iter);
    let (win_x, win_y) =
        view.buffer_to_window_coords(gtk::TextWindowType::Widget, rect.x(), rect.y() + rect.height());
    let anchor = gdk::Rectangle::new(win_x, win_y, 1, 1);
    pop.set_pointing_to(Some(&anchor));
    if !pop.is_visible() {
        pop.popup();
    }
}

fn insert_suggested_token(state: &Rc<AppState>, token: &str) {
    let Some((_, tab_data)) = state.get_current_tab() else {
        return;
    };
    let ext = state.get_active_ext();

    let view = {
        let d = tab_data.borrow();
        let buf: &gtk::TextBuffer = d.buffer.upcast_ref();
        let (mut word_start, mut cursor_iter, _) = get_word_prefix_at_cursor(buf);
        let start_off = word_start.offset();
        let base_indent = get_line_leading_indent(buf, &word_start);
        let completed = get_completed_token_text(token, &ext, &base_indent);
        let cursor_offset = start_off + get_token_cursor_char_offset(&completed);

        buf.begin_user_action();
        buf.delete(&mut word_start, &mut cursor_iter);
        let mut ins_iter = buf.iter_at_offset(start_off);
        buf.insert(&mut ins_iter, &completed);
        let target_iter = buf.iter_at_offset(cursor_offset);
        buf.place_cursor(&target_iter);
        buf.end_user_action();
        d.view.clone()
    };

    state.hide_token_popover();
    view.grab_focus();
}

fn attach_autoclose_and_autofill(state: &Rc<AppState>, tab_data: &Rc<RefCell<EditorTabData>>) {
    let key_ctrl = gtk::EventControllerKey::builder()
        .propagation_phase(gtk::PropagationPhase::Capture)
        .build();

    let s = Rc::clone(state);
    let td = Rc::clone(tab_data);

    key_ctrl.connect_key_pressed(move |_, keyval, _keycode, modifiers| {
        if !s.active_profile().autoclose_enabled {
            return glib::Propagation::Proceed;
        }

        let mods = modifiers
            & (gdk::ModifierType::CONTROL_MASK
                | gdk::ModifierType::ALT_MASK
                | gdk::ModifierType::SUPER_MASK);
        if !mods.is_empty() {
            return glib::Propagation::Proceed;
        }

        let pop_pair = s.token_popover.borrow().clone();
        if let Some((ref pop, ref list_box)) = pop_pair
            && pop.is_visible()
        {
            if keyval == gdk::Key::Escape {
                s.hide_token_popover();
                return glib::Propagation::Stop;
            }
            if keyval == gdk::Key::Down {
                let idx = list_box
                    .selected_row()
                    .map(|r| r.index() + 1)
                    .unwrap_or(0);
                if let Some(next_row) = list_box.row_at_index(idx) {
                    list_box.select_row(Some(&next_row));
                }
                return glib::Propagation::Stop;
            }
            if keyval == gdk::Key::Up {
                let idx = list_box
                    .selected_row()
                    .map(|r| r.index() - 1)
                    .unwrap_or(0);
                if idx >= 0
                    && let Some(prev_row) = list_box.row_at_index(idx)
                {
                    list_box.select_row(Some(&prev_row));
                }
                return glib::Propagation::Stop;
            }
            if keyval == gdk::Key::Return
                || keyval == gdk::Key::KP_Enter
                || keyval == gdk::Key::Tab
                || keyval == gdk::Key::KP_Tab
            {
                if let Some(sel) = list_box.selected_row() {
                    let tok = unsafe {
                        sel.data::<String>("token-text")
                            .map(|p| p.as_ref().clone())
                    };
                    if let Some(t) = tok
                        && !t.is_empty()
                    {
                        insert_suggested_token(&s, &t);
                        return glib::Propagation::Stop;
                    }
                }
            }
        }

        if keyval == gdk::Key::Tab || keyval == gdk::Key::KP_Tab {
            let ext = s.get_active_ext();
            let buffer = td.borrow().buffer.clone();
            let expanded = try_expand_snippet(buffer.upcast_ref(), &ext);
            if expanded {
                s.hide_token_popover();
                return glib::Propagation::Stop;
            }
            return glib::Propagation::Proceed;
        }

        if keyval == gdk::Key::Return || keyval == gdk::Key::KP_Enter {
            s.hide_token_popover();
            let buffer = td.borrow().buffer.clone();
            let expanded = try_expand_pair_newline(buffer.upcast_ref());
            return if expanded {
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            };
        }

        if keyval == gdk::Key::BackSpace {
            let buffer = td.borrow().buffer.clone();
            let removed = try_remove_empty_pair(buffer.upcast_ref());
            if removed {
                return glib::Propagation::Stop;
            }
            schedule_token_suggestions(&s, &td);
            return glib::Propagation::Proceed;
        }

        let Some(ch) = keyval.to_unicode() else {
            return glib::Propagation::Proceed;
        };
        let typed = ch.to_string();
        let closing = get_closing_pair(&typed);

        // Clone the buffer so no RefCell borrow is held while we edit it.
        let buffer = td.borrow().buffer.clone();
        let buf: &gtk::TextBuffer = buffer.upcast_ref();
        let mut iter = buf.iter_at_mark(&buf.get_insert());

        if is_closing_char(&typed) {
            let mut next_iter = iter;
            if next_iter.forward_char() && buf.text(&iter, &next_iter, false) == typed {
                buf.place_cursor(&next_iter);
                return glib::Propagation::Stop;
            }
        }

        if typed == "\"" || typed == "'" || typed == "`" {
            let mut prev_iter = iter;
            if prev_iter.backward_char() {
                let prev_str = buf.text(&prev_iter, &iter, false);
                let mut chars = prev_str.chars();
                if let (Some(pc), None) = (chars.next(), chars.next())
                    && (is_ident_char(pc) || prev_str == typed)
                {
                    return glib::Propagation::Proceed;
                }
            }
        }

        if let Some(close_str) = closing {
            s.hide_token_popover();
            buf.begin_user_action();
            buf.insert(&mut iter, &format!("{typed}{close_str}"));
            let mut cursor_back = iter;
            cursor_back.backward_char();
            buf.place_cursor(&cursor_back);
            buf.end_user_action();
            return glib::Propagation::Stop;
        }

        schedule_token_suggestions(&s, &td);
        glib::Propagation::Proceed
    });

    tab_data.borrow().view.add_controller(key_ctrl);
}

/* =========================================================================
 * File Manager, File Open/Save & Session Persistence
 * ========================================================================= */

pub fn sync_file_manager_dir_from_active_tab(state: &Rc<AppState>) {
    let prev_dir = state.current_fm_dir.borrow().clone();
    if let Some((_, data)) = state.get_current_tab()
        && let Some(ref f) = data.borrow().file
        && let Some(parent) = f.parent().and_then(|p| p.path())
        && parent.is_dir()
    {
        *state.current_fm_dir.borrow_mut() = parent;
    }
    let changed = prev_dir != *state.current_fm_dir.borrow();
    refresh_file_manager(state, changed);
}

pub fn refresh_file_manager(state: &Rc<AppState>, force: bool) {
    {
        let mut dir = state.current_fm_dir.borrow_mut();
        if !dir.is_dir() {
            *dir = glib::home_dir();
        }
    }

    let cur_dir = state.current_fm_dir.borrow().clone();
    if !force
        && state.last_fm_rendered_dir.borrow().as_ref() == Some(&cur_dir)
        && state.fm_list_box.first_child().is_some()
    {
        return;
    }

    let home = glib::home_dir();
    let home_str = home.to_string_lossy();
    let cur_str = cur_dir.to_string_lossy();
    let display_dir = if !home_str.is_empty() && cur_str.starts_with(home_str.as_ref()) {
        let rest = &cur_str[home_str.len()..];
        if rest.is_empty() {
            "~".to_string()
        } else {
            format!("~{rest}")
        }
    } else if cur_str.is_empty() {
        std::path::MAIN_SEPARATOR_STR.to_string()
    } else {
        cur_str.to_string()
    };

    state.fm_dir_label.set_label(&display_dir);
    state.fm_dir_label.set_tooltip_text(Some(&cur_str));

    while let Some(child) = state.fm_list_box.first_child() {
        state.fm_list_box.remove(&child);
    }

    let mut dirs: Vec<(String, PathBuf)> = Vec::new();
    let mut files: Vec<(String, PathBuf)> = Vec::new();

    match fs::read_dir(&cur_dir) {
        Ok(entries) => {
            for entry in entries.flatten() {
                let path = entry.path();
                let name = entry.file_name().to_string_lossy().to_string();
                if path.is_dir() {
                    dirs.push((name, path));
                } else {
                    files.push((name, path));
                }
            }
        }
        Err(err) => {
            state.append_status(&format!("File manager read error: {err}"));
        }
    }

    dirs.sort_by_cached_key(|(name, _)| name.to_lowercase());
    files.sort_by_cached_key(|(name, _)| name.to_lowercase());

    for (name, path) in dirs {
        state
            .fm_list_box
            .append(&create_fm_row(state, &name, &path, true));
    }
    for (name, path) in files {
        state
            .fm_list_box
            .append(&create_fm_row(state, &name, &path, false));
    }

    *state.last_fm_rendered_dir.borrow_mut() = Some(cur_dir);
}

fn create_fm_row(
    state: &Rc<AppState>,
    name: &str,
    full_path: &Path,
    is_dir: bool,
) -> gtk::ListBoxRow {
    let row = gtk::ListBoxRow::new();
    let hbox = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(6)
        .margin_top(4)
        .margin_bottom(4)
        .margin_start(6)
        .margin_end(4)
        .build();

    let icon = gtk::Image::from_icon_name(if is_dir {
        "folder-symbolic"
    } else {
        "text-x-generic-symbolic"
    });
    let label = gtk::Label::builder()
        .label(name)
        .xalign(0.0)
        .hexpand(true)
        .ellipsize(pango::EllipsizeMode::End)
        .build();
    if is_dir {
        label.add_css_class("heading");
    }

    let del_btn = gtk::Button::from_icon_name("user-trash-symbolic");
    del_btn.add_css_class("flat");
    del_btn.set_tooltip_text(Some(&format!("Delete {name}")));
    {
        let s = Rc::clone(state);
        let n = name.to_string();
        let p = full_path.to_path_buf();
        del_btn.connect_clicked(move |_| confirm_delete_fm_entry(&s, &n, &p, is_dir));
    }

    // Also allow clicking row directly to open dir/file
    let row_click = gtk::GestureClick::new();
    {
        let s = Rc::clone(state);
        let p = full_path.to_path_buf();
        row_click.connect_released(move |_, _, _, _| {
            if is_dir {
                *s.current_fm_dir.borrow_mut() = p.clone();
                refresh_file_manager(&s, true);
            } else {
                let gf = gio::File::for_path(&p);
                open_file_in_tab(&s, &gf);
                s.schedule_save_session();
            }
        });
    }
    label.add_controller(row_click);

    hbox.append(&icon);
    hbox.append(&label);
    hbox.append(&del_btn);
    row.set_child(Some(&hbox));
    row
}

fn confirm_delete_fm_entry(state: &Rc<AppState>, name: &str, full_path: &Path, is_dir: bool) {
    let kind = if is_dir { "Folder" } else { "File" };
    let dialog = adw::AlertDialog::new(
        Some(&format!("Delete {kind}?")),
        Some(&format!("Remove \"{name}\" from disk? This cannot be undone.")),
    );
    dialog.add_response("cancel", "Cancel");
    dialog.add_response("delete", "Delete");
    dialog.set_response_appearance("delete", adw::ResponseAppearance::Destructive);
    dialog.set_default_response(Some("cancel"));
    dialog.set_close_response("cancel");

    let s = Rc::clone(state);
    let path_c = full_path.to_path_buf();
    dialog.connect_response(None, move |_, resp| {
        if resp != "delete" {
            return;
        }
        let res = if path_c.is_dir() {
            fs::remove_dir_all(&path_c)
        } else {
            fs::remove_file(&path_c)
        };
        match res {
            Ok(()) => {
                close_tabs_for_deleted_path(&s, &path_c, is_dir);
                s.append_status(&format!("Deleted {}", path_c.display()));
                refresh_file_manager(&s, true);
                s.schedule_save_session();
            }
            Err(err) => {
                let msg = err.to_string();
                s.append_status(&format!("Delete error: {msg}"));
                s.show_status_dialog("Delete Error", &msg);
            }
        }
    });

    dialog.present(Some(&state.window));
}

fn close_tabs_for_deleted_path(state: &Rc<AppState>, deleted_path: &Path, is_dir: bool) {
    let n = state.tab_view.n_pages();
    for i in (0..n).rev() {
        let Some((page, data)) = state.get_tab_data_at(i) else {
            continue;
        };
        let matches = {
            let d = data.borrow();
            d.file
                .as_ref()
                .and_then(|f| f.path())
                .is_some_and(|p| p == deleted_path || (is_dir && p.starts_with(deleted_path)))
        };
        if matches {
            state.set_tab_dirty_state(&page, &data, false);
            let view_w: gtk::Widget = data.borrow().view.clone().upcast();
            state.detach_token_popover_if_parent(&view_w);
            state.tab_view.close_page(&page);
        }
    }
}

fn create_file_in_current_fm_dir(state: &Rc<AppState>) {
    let cur_dir = state.current_fm_dir.borrow().clone();
    let mut target_path = cur_dir.join("untitled.txt");
    let mut counter = 1;
    while target_path.exists() {
        target_path = cur_dir.join(format!("untitled_{counter}.txt"));
        counter += 1;
    }

    let basename = target_path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "untitled.txt".to_string());
    let target_str = target_path.to_string_lossy().to_string();
    let fmt = find_format_for_path(&target_str);
    let starter = build_starter_content(fmt, &basename);
    let gf = gio::File::for_path(&target_path);
    if !write_file_contents(&gf, &starter) {
        return;
    }

    create_new_tab(state, Some(gf), &basename, &starter);
    refresh_file_manager(state, true);
    state.schedule_save_session();
    state.append_status(&format!("Created {target_str}"));
}

pub fn write_file_contents(file: &gio::File, content: &str) -> bool {
    if let Some(path) = file.path()
        && let Some(parent) = path.parent()
    {
        let _ = fs::create_dir_all(parent);
    }
    match file.replace_contents(
        content.as_bytes(),
        None,
        false,
        gio::FileCreateFlags::NONE,
        gio::Cancellable::NONE,
    ) {
        Ok(_) => true,
        Err(err) => {
            eprintln!("Warning: File write failed: {err}");
            false
        }
    }
}

fn recreate_missing_file(state: &Rc<AppState>, file: &gio::File, path_str: &str) -> bool {
    let fmt = find_format_for_path(path_str);
    let basename = Path::new(path_str)
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "untitled.txt".to_string());
    let starter = build_starter_content(fmt, &basename);
    if !write_file_contents(file, &starter) {
        return false;
    }
    state.append_status(&format!("Recreated missing file: {path_str}"));
    true
}

fn restore_session(state: &Rc<AppState>) {
    state.restoring_session.set(true);
    let mut active_index: i32 = 0;
    let mut opened_count: usize = 0;

    if state.paths.session_path.exists() {
        match fs::read_to_string(&state.paths.session_path) {
            Ok(content) => {
                for raw_line in content.lines() {
                    let line = raw_line.trim();
                    if line.is_empty() || line.starts_with('#') {
                        continue;
                    }
                    if let Some(val) = line.strip_prefix("active=") {
                        if let Ok(idx) = val.trim().parse::<i32>() {
                            active_index = idx;
                        }
                    } else if let Some(path_raw) = line.strip_prefix("file=") {
                        let path_str = path_raw.trim();
                        if path_str.is_empty() {
                            continue;
                        }
                        let gf = gio::File::for_path(path_str);
                        if !gf.query_exists(gio::Cancellable::NONE)
                            && !recreate_missing_file(state, &gf, path_str)
                        {
                            continue;
                        }
                        if open_file_in_tab(state, &gf) {
                            opened_count += 1;
                        }
                    }
                }
            }
            Err(err) => eprintln!("Warning: Failed to restore session: {err}"),
        }
    }

    state.restoring_session.set(false);

    if opened_count > 0 {
        let max_idx = (state.tab_view.n_pages() - 1).max(0);
        let clamped = active_index.clamp(0, max_idx);
        let page = state.tab_view.nth_page(clamped);
        state.tab_view.set_selected_page(&page);
        refresh_active_tab_state(state);
        state.append_status(&format!("Restored {opened_count} session file(s)."));
    }
}

fn on_open_clicked(state: &Rc<AppState>) {
    let dialog = gtk::FileDialog::new();
    let s = Rc::clone(state);
    dialog.open(Some(&state.window), gio::Cancellable::NONE, move |res| match res {
        Ok(file) => {
            open_file_in_tab(&s, &file);
            sync_file_manager_dir_from_active_tab(&s);
            s.schedule_save_session();
            let path_str = file
                .path()
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_default();
            s.append_status(&format!("Opened {path_str}"));
        }
        Err(err) => {
            report_dialog_error(&s, "Open", &err);
        }
    });
}

pub fn open_file_in_tab(state: &Rc<AppState>, file: &gio::File) -> bool {
    let n = state.tab_view.n_pages();
    for i in 0..n {
        if let Some((existing_page, existing_data)) = state.get_tab_data_at(i)
            && existing_data
                .borrow()
                .file
                .as_ref()
                .is_some_and(|f| f.equal(file))
        {
            state.tab_view.set_selected_page(&existing_page);
            if !state.restoring_session.get() {
                refresh_active_tab_state(state);
            }
            return true;
        }
    }

    match file.load_contents(gio::Cancellable::NONE) {
        Ok((contents, _)) => {
            let basename = file_basename(file, "Untitled");
            let text = String::from_utf8_lossy(&contents).into_owned();
            create_new_tab(state, Some(file.clone()), &basename, &text);
            if !state.restoring_session.get() {
                refresh_active_tab_state(state);
            }
            true
        }
        Err(err) => {
            let msg = err.to_string();
            state.append_status(&format!("Read error: {msg}"));
            state.show_status_dialog("Read Error", &msg);
            false
        }
    }
}

pub fn save_current_tab(state: &Rc<AppState>, notify_saved: bool) -> bool {
    let Some((page, data)) = state.get_current_tab() else {
        return false;
    };

    if data.borrow().file.is_none() {
        let initial_name = display_title(&page);
        let dialog = gtk::FileDialog::builder()
            .initial_name(&initial_name)
            .build();
        let s = Rc::clone(state);
        let p = page.clone();
        let d = Rc::clone(&data);
        dialog.save(
            Some(&state.window),
            gio::Cancellable::NONE,
            move |res| match res {
                Ok(chosen) => {
                    d.borrow_mut().file = Some(chosen);
                    s.apply_saved_labels_to_tab(&d, &p);
                    write_tab_to_disk(&s, &p, &d, notify_saved);
                    sync_file_manager_dir_from_active_tab(&s);
                    s.schedule_save_session();
                }
                Err(err) => {
                    report_dialog_error(&s, "Save", &err);
                }
            },
        );
        return false;
    }

    write_tab_to_disk(state, &page, &data, notify_saved)
}

pub fn write_tab_to_disk(
    state: &Rc<AppState>,
    page: &adw::TabPage,
    data: &Rc<RefCell<EditorTabData>>,
    notify_saved: bool,
) -> bool {
    let (file_opt, text) = {
        let d = data.borrow();
        let (start, end) = d.buffer.bounds();
        let t = d.buffer.text(&start, &end, true).to_string();
        (d.file.clone(), t)
    };
    let Some(file) = file_opt else {
        return false;
    };

    if !write_file_contents(&file, &text) {
        let base = file_basename(&file, "file");
        state.append_status(&format!("Save failed for {base}"));
        state.show_status_dialog("Save Failed", "Could not write file to disk.");
        return false;
    }

    let basename = file_basename(&file, "Untitled");
    let full_path = file
        .path()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|| basename.clone());

    // Signal handlers (modified-changed) re-borrow the tab data, so never hold a
    // RefCell borrow while touching the buffer.
    let buffer = {
        let mut d = data.borrow_mut();
        d.dirty = false;
        d.buffer.clone()
    };
    state.sync_tab_labels_to_store(&data.borrow(), Some(page));

    state.syncing_title.set(true);
    buffer.set_modified(false);
    buffer.set_language(state.lang_mgr.guess_language(Some(&basename), None).as_ref());
    page.set_title(&basename);
    state.syncing_title.set(false);
    state.set_tab_dirty_state(page, data, false);

    state.schedule_save_line_labels();
    refresh_active_tab_state(state);
    refresh_file_manager(state, true);
    state.schedule_save_session();

    state.append_status(&format!("saved successfully ({full_path})"));
    if notify_saved {
        state.select_bottom_tab("status");
        state.show_status_dialog("Saved", &format!("saved successfully\n\n{full_path}"));
    }
    true
}

/* =========================================================================
 * Build Runner & VTE Terminal
 * ========================================================================= */

#[cfg(feature = "vte")]
fn start_shell(state: &Rc<AppState>) {
    use vte4::prelude::*;

    let home = glib::home_dir();
    let home_str = home.to_string_lossy();
    let argv = ["/bin/bash"];
    state.terminal.spawn_async(
        vte4::PtyFlags::DEFAULT,
        Some(home_str.as_ref()),
        &argv,
        &[],
        glib::SpawnFlags::SEARCH_PATH,
        || {},
        -1,
        gio::Cancellable::NONE,
        |_| {},
    );
}

fn highlight_error_lines_from_output(state: &Rc<AppState>, output: &str) {
    for (file_opt, line) in extract_error_locations(output) {
        state.highlight_error_line_in_editor(file_opt.as_deref(), line);
    }
}

fn run_compiler_subprocess(
    state: &Rc<AppState>,
    action_label: &str,
    dir: &Path,
    command_line: &str,
) {
    state.select_bottom_tab("compiler");
    state.append_compiler(
        &format!("--- {action_label} ({}) ---", dir.display()),
        false,
    );
    state.append_compiler(&format!("$ {command_line}"), false);
    state.clear_error_highlights_all_tabs();

    let launcher = gio::SubprocessLauncher::new(
        gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_PIPE,
    );
    launcher.set_cwd(dir);

    let argv: [&OsStr; 3] = if cfg!(windows) {
        [
            OsStr::new("cmd.exe"),
            OsStr::new("/C"),
            OsStr::new(command_line),
        ]
    } else {
        [
            OsStr::new("/bin/sh"),
            OsStr::new("-c"),
            OsStr::new(command_line),
        ]
    };

    match launcher.spawn(&argv) {
        Ok(proc) => {
            let s = Rc::clone(state);
            let label = action_label.to_string();
            let proc_clone = proc.clone();
            proc.communicate_utf8_async(None, gio::Cancellable::NONE, move |res| match res {
                Ok((stdout_opt, stderr_opt)) => {
                    let ok = proc_clone.is_successful();
                    let code = proc_clone.exit_status();
                    let out_clean = stdout_opt
                        .as_deref()
                        .map(sanitize_output_text)
                        .unwrap_or_default();
                    let err_clean = stderr_opt
                        .as_deref()
                        .map(sanitize_output_text)
                        .unwrap_or_default();

                    if !out_clean.is_empty() {
                        s.append_compiler(&out_clean, false);
                    }
                    if !err_clean.is_empty() {
                        s.append_compiler(&err_clean, !ok);
                    }
                    if !ok || !err_clean.is_empty() {
                        let combined = format!("{err_clean}\n{out_clean}");
                        highlight_error_lines_from_output(&s, &combined);
                    }

                    let mut details = if !err_clean.is_empty() {
                        err_clean
                    } else {
                        out_clean
                    };
                    if details.chars().count() > 400 {
                        let truncated: String = details.chars().take(400).collect();
                        details = format!("{truncated}...");
                    }

                    if ok {
                        let heading = if label == "Compile" {
                            "Compiled successfully".to_string()
                        } else {
                            format!("{label} Completed")
                        };
                        let body = if details.is_empty() {
                            heading.clone()
                        } else {
                            format!("{heading}\n\n{details}")
                        };
                        s.append_compiler(&format!("[{label}] {heading}\n"), false);
                        s.append_status(&format!("{label}: {heading}"));
                        s.show_status_dialog(&heading, &body);
                    } else {
                        let heading = format!("{label} Failed");
                        let body = if details.is_empty() {
                            format!("{label} failed (exit code {code}).")
                        } else {
                            format!("{label} failed (exit code {code}).\n\n{details}")
                        };
                        s.append_compiler(&format!("[{label}] Failed (exit code {code})\n"), true);
                        s.append_status(&format!("{label} failed (exit code {code})"));
                        s.show_status_dialog(&heading, &body);
                    }
                }
                Err(err) => {
                    let clean_err = sanitize_output_text(&err.to_string());
                    s.append_compiler(&format!("[{label}] Error: {clean_err}\n"), true);
                    s.append_status(&format!("{label} error: {clean_err}"));
                    s.show_status_dialog(&format!("{label} Error"), &clean_err);
                }
            });
        }
        Err(err) => {
            let clean_err = sanitize_output_text(&err.to_string());
            state.append_compiler(&format!("Launch error: {clean_err}\n"), true);
            state.append_status(&format!("Launch error: {clean_err}"));
            state.show_status_dialog("Launch Error", &clean_err);
        }
    }
}

fn run_action(state: &Rc<AppState>, mode: &str) {
    let Some((page, data)) = state.get_current_tab() else {
        return;
    };

    if data.borrow().file.is_none() {
        state.append_status(&format!("Unsaved tab: prompting to save before {mode}."));
        save_current_tab(state, false);
        return;
    }

    if !write_tab_to_disk(state, &page, &data, false) {
        return;
    }

    let file_opt = data.borrow().file.clone();
    let Some(file) = file_opt else {
        return;
    };
    let Some(dir) = file.parent().and_then(|p| p.path()) else {
        return;
    };
    let filename = file
        .basename()
        .map(|b| b.to_string_lossy().to_string())
        .unwrap_or_default();

    let ext = get_extension(&filename).to_lowercase();
    let stem = strip_extension(&filename);

    let template_cmd = if mode == "make" {
        Some(
            state
                .get_cmd("global", "make")
                .unwrap_or_else(|| default_make_command().to_string()),
        )
    } else {
        state.get_cmd(&ext, mode)
    };

    let Some(cmd) = template_cmd.filter(|c| !c.trim().is_empty()) else {
        let msg = format!("No {mode} command configured for .{ext}.");
        state.append_status(&msg);
        state.show_status_dialog("Command Not Configured", &msg);
        return;
    };

    let dir_str = dir.to_string_lossy();
    let expanded = cmd
        .replace("%f", &filename)
        .replace("%e", &stem)
        .replace("%d", &dir_str);

    #[cfg(feature = "vte")]
    {
        use vte4::prelude::*;

        if mode == "compile" || mode == "make" {
            let label = if mode == "compile" { "Compile" } else { "Make" };
            run_compiler_subprocess(state, label, &dir, &expanded);
        } else {
            state.select_bottom_tab("terminal");
            state.append_status(&format!("Running {filename} in {dir_str}"));
            let line = format!(
                "cd {} && {}\n",
                crate::runner::shell_escape(&dir_str),
                expanded
            );
            state.terminal.feed_child(line.as_bytes());
        }
    }

    #[cfg(not(feature = "vte"))]
    {
        let label = match mode {
            "compile" => "Compile",
            "make" => "Make",
            _ => "Run",
        };
        run_compiler_subprocess(state, label, &dir, &expanded);
    }
}

/* =========================================================================
 * Keyboard Shortcuts
 * ========================================================================= */

fn add_shortcut_action<F: Fn() -> glib::Propagation + 'static>(
    ctrl: &gtk::ShortcutController,
    accel: &str,
    cb: F,
) {
    let trigger = gtk::ShortcutTrigger::parse_string(accel);
    let action = gtk::CallbackAction::new(move |_, _| cb());
    ctrl.add_shortcut(gtk::Shortcut::new(trigger, Some(action)));
}

fn setup_shortcuts(state: &Rc<AppState>) {
    let controller = gtk::ShortcutController::new();
    controller.set_scope(gtk::ShortcutScope::Managed);

    {
        let s = Rc::clone(state);
        add_shortcut_action(&controller, "<Control>n", move || {
            open_new_file_dialog(&s);
            glib::Propagation::Stop
        });
    }
    {
        let s = Rc::clone(state);
        add_shortcut_action(&controller, "<Control>o", move || {
            on_open_clicked(&s);
            glib::Propagation::Stop
        });
    }
    {
        let s = Rc::clone(state);
        add_shortcut_action(&controller, "<Control>s", move || {
            save_current_tab(&s, true);
            glib::Propagation::Stop
        });
    }
    {
        let s = Rc::clone(state);
        add_shortcut_action(&controller, "<Control>w", move || {
            if let Some(page) = s.tab_view.selected_page() {
                s.tab_view.close_page(&page);
            }
            glib::Propagation::Stop
        });
    }
    {
        let s = Rc::clone(state);
        add_shortcut_action(&controller, "<Control>f", move || {
            s.search_entry.grab_focus();
            glib::Propagation::Stop
        });
    }
    {
        let s = Rc::clone(state);
        add_shortcut_action(&controller, "<Control>comma", move || {
            open_theme_profiles_dialog(&s);
            glib::Propagation::Stop
        });
    }
    {
        let s = Rc::clone(state);
        add_shortcut_action(&controller, "<Control>b", move || {
            if let Some((_, data)) = s.get_current_tab() {
                let line_idx = {
                    let d = data.borrow();
                    let iter = d.buffer.iter_at_mark(&d.buffer.get_insert());
                    iter.line()
                };
                open_line_label_dialog(&s, &data, line_idx);
            }
            glib::Propagation::Stop
        });
    }
    {
        let s = Rc::clone(state);
        add_shortcut_action(&controller, "F8", move || {
            run_action(&s, "compile");
            glib::Propagation::Stop
        });
    }
    {
        let s = Rc::clone(state);
        add_shortcut_action(&controller, "F9", move || {
            run_action(&s, "make");
            glib::Propagation::Stop
        });
    }
    {
        let s = Rc::clone(state);
        add_shortcut_action(&controller, "F5", move || {
            run_action(&s, "run");
            glib::Propagation::Stop
        });
    }

    state.window.add_controller(controller);

    let save_guard = gtk::EventControllerKey::builder()
        .propagation_phase(gtk::PropagationPhase::Capture)
        .build();
    {
        let s = Rc::clone(state);
        save_guard.connect_key_pressed(move |_, keyval, _, modifiers| {
            let ctrl_only = modifiers
                & (gdk::ModifierType::CONTROL_MASK
                    | gdk::ModifierType::ALT_MASK
                    | gdk::ModifierType::SUPER_MASK
                    | gdk::ModifierType::SHIFT_MASK);
            if ctrl_only == gdk::ModifierType::CONTROL_MASK
                && (keyval == gdk::Key::s || keyval == gdk::Key::S)
            {
                save_current_tab(&s, true);
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
    }
    state.window.add_controller(save_guard);
}
