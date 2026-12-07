use std::cell::Cell;
use std::rc::Rc;

use adw::prelude::*;

use crate::config::sanitize_profile_name;
use crate::models::{
    EditorTabData, LANG_FORMATS, LineLabelEntry, ThemeProfile, build_starter_content,
    get_copyright_holder,
};
use crate::state::AppState;
use crate::themes::{
    APP_THEME_IDS, APP_THEME_LABELS, TERM_THEME_IDS, TERM_THEME_LABELS,
};

/// Edits an existing label; does nothing if the line has none.
pub fn open_edit_line_label_dialog(
    state: &Rc<AppState>,
    tab_data: &Rc<std::cell::RefCell<EditorTabData>>,
    line_index: i32,
) {
    let existing = tab_data.borrow().find_label_for_line(line_index).cloned();
    if existing.is_some() {
        show_line_label_dialog(state, tab_data, line_index, existing);
    }
}

/// Opens the label dialog for a line: editing if it already has a label, creating otherwise.
pub fn open_line_label_dialog(
    state: &Rc<AppState>,
    tab_data: &Rc<std::cell::RefCell<EditorTabData>>,
    line_idx: i32,
) {
    let existing = tab_data.borrow().find_label_for_line(line_idx).cloned();
    show_line_label_dialog(state, tab_data, line_idx, existing);
}

fn show_line_label_dialog(
    state: &Rc<AppState>,
    tab_data: &Rc<std::cell::RefCell<EditorTabData>>,
    line_idx: i32,
    existing: Option<LineLabelEntry>,
) {
    let editing = existing.is_some();
    let line_no = line_idx + 1;
    let (init_name, init_desc) = existing
        .map(|e| (e.label, e.description))
        .unwrap_or_else(|| (line_no.to_string(), String::new()));
    let (window_title, group_title, desc_title, width, height) = if editing {
        (
            format!("Edit Line Label (Line {line_no})"),
            format!("Line {line_no} Label Details"),
            "Description",
            420,
            290,
        )
    } else {
        (
            format!("Line {line_no} Label"),
            format!("Label on Line {line_no}"),
            "Description (optional)",
            400,
            270,
        )
    };

    let dialog = adw::Window::builder()
        .transient_for(&state.window)
        .modal(true)
        .default_width(width)
        .default_height(height)
        .title(window_title)
        .build();

    let vbox = gtk::Box::new(gtk::Orientation::Vertical, 0);
    dialog.set_content(Some(&vbox));

    let d_header = adw::HeaderBar::new();
    let save_btn = gtk::Button::with_label("Save");
    save_btn.add_css_class("suggested-action");
    d_header.pack_end(&save_btn);
    vbox.append(&d_header);

    let clamp = adw::Clamp::builder()
        .margin_top(16)
        .margin_bottom(16)
        .margin_start(16)
        .margin_end(16)
        .build();
    vbox.append(&clamp);

    let group = adw::PreferencesGroup::builder().title(group_title).build();
    clamp.set_child(Some(&group));

    let name_row = adw::EntryRow::builder()
        .title("Label Name")
        .text(&init_name)
        .build();
    group.add(&name_row);

    let desc_row = adw::EntryRow::builder()
        .title(desc_title)
        .text(&init_desc)
        .build();
    group.add(&desc_row);

    let commit: Rc<dyn Fn()> = {
        let state = Rc::clone(state);
        let tab_data = Rc::clone(tab_data);
        let dialog = dialog.clone();
        let name_row = name_row.clone();
        let desc_row = desc_row.clone();
        Rc::new(move || {
            let mut name = name_row.text().trim().to_string();
            if name.is_empty() {
                name = line_no.to_string();
            }
            let desc = desc_row.text().trim().to_string();
            state.set_line_label(&tab_data, line_idx, name.clone(), desc);
            crate::window::refresh_line_labels_list(&state);
            state.schedule_save_line_labels();
            state.append_status(&if editing {
                format!("Updated label \"{name}\" on line {line_no}.")
            } else {
                format!("Saved line label \"{name}\" at line {line_no}.")
            });
            dialog.close();
        })
    };

    {
        let commit = Rc::clone(&commit);
        save_btn.connect_clicked(move |_| commit());
    }
    {
        let commit = Rc::clone(&commit);
        name_row.connect_entry_activated(move |_| commit());
    }
    desc_row.connect_entry_activated(move |_| commit());

    dialog.present();
}

pub fn open_theme_profiles_dialog(state: &Rc<AppState>) {
    let dialog = adw::Window::builder()
        .transient_for(&state.window)
        .modal(true)
        .default_width(540)
        .default_height(650)
        .title("Themes, Plugins & Profiles")
        .build();

    let vbox = gtk::Box::new(gtk::Orientation::Vertical, 0);
    dialog.set_content(Some(&vbox));

    let d_header = adw::HeaderBar::new();
    let done_btn = gtk::Button::with_label("Done");
    done_btn.add_css_class("suggested-action");
    {
        let dialog = dialog.clone();
        done_btn.connect_clicked(move |_| dialog.close());
    }
    d_header.pack_end(&done_btn);
    vbox.append(&d_header);

    let scroll = gtk::ScrolledWindow::builder().vexpand(true).build();
    vbox.append(&scroll);

    let clamp = adw::Clamp::builder()
        .margin_top(16)
        .margin_bottom(18)
        .margin_start(18)
        .margin_end(18)
        .build();
    scroll.set_child(Some(&clamp));

    let content_box = gtk::Box::new(gtk::Orientation::Vertical, 16);
    clamp.set_child(Some(&content_box));

    let prof_group = adw::PreferencesGroup::builder()
        .title("Theme Profiles")
        .description("Switch between saved theme profiles or create a new one")
        .build();
    content_box.append(&prof_group);

    let profile_names: Vec<String> = state.profile_order.borrow().clone();
    let name_strs: Vec<&str> = profile_names.iter().map(String::as_str).collect();
    let profile_list_model = gtk::StringList::new(&name_strs);

    let profile_row = adw::ComboRow::builder()
        .title("Active Profile")
        .model(&profile_list_model)
        .build();
    prof_group.add(&profile_row);

    let new_prof_row = adw::EntryRow::builder()
        .title("New Profile Name")
        .build();
    let add_prof_btn = gtk::Button::builder()
        .label("Create")
        .valign(gtk::Align::Center)
        .build();
    add_prof_btn.add_css_class("suggested-action");
    new_prof_row.add_suffix(&add_prof_btn);
    prof_group.add(&new_prof_row);

    let delete_row = adw::ActionRow::builder()
        .title("Delete Current Profile")
        .subtitle("Built-in Default and VS Code Blue profiles cannot be deleted")
        .build();
    let delete_btn = gtk::Button::builder()
        .label("Delete")
        .valign(gtk::Align::Center)
        .build();
    delete_btn.add_css_class("destructive-action");
    delete_row.add_suffix(&delete_btn);
    prof_group.add(&delete_row);

    let plugins_group = adw::PreferencesGroup::builder()
        .title("Plugins")
        .description("Enable or disable built-in editor extensions")
        .build();
    content_box.append(&plugins_group);

    let fm_plugin_row = adw::SwitchRow::builder()
        .title("File Manager")
        .subtitle("Browse current directory and manage files beside the editor")
        .build();
    plugins_group.add(&fm_plugin_row);

    let autoclose_plugin_row = adw::SwitchRow::builder()
        .title("Bracket Autoclose & Snippet Autofill")
        .subtitle("Auto-pair (), [], {}, quotes, expand Enter blocks, and expand Tab snippets")
        .build();
    plugins_group.add(&autoclose_plugin_row);

    let editor_group = adw::PreferencesGroup::builder()
        .title("Window & Editor Theme")
        .build();
    content_box.append(&editor_group);

    let app_theme_row = adw::ComboRow::builder()
        .title("Window Color Scheme")
        .model(&gtk::StringList::new(APP_THEME_LABELS))
        .build();
    editor_group.add(&app_theme_row);

    let mut scheme_ids: Vec<String> = vec!["auto".to_string()];
    let mut scheme_labels: Vec<String> = vec!["Auto (Match Window)".to_string()];
    for id in state.scheme_mgr.scheme_ids() {
        let label = state
            .scheme_mgr
            .scheme(&id)
            .map(|s| s.name().to_string())
            .unwrap_or_else(|| id.to_string());
        scheme_ids.push(id.to_string());
        scheme_labels.push(label);
    }
    let scheme_label_refs: Vec<&str> = scheme_labels.iter().map(String::as_str).collect();
    let style_scheme_row = adw::ComboRow::builder()
        .title("Syntax Highlighting Theme")
        .model(&gtk::StringList::new(&scheme_label_refs))
        .build();
    editor_group.add(&style_scheme_row);

    let editor_font_row = adw::EntryRow::builder()
        .title("Editor Font (e.g. Monospace 11)")
        .build();
    editor_group.add(&editor_font_row);

    let tab_width_row = adw::SpinRow::with_range(2.0, 8.0, 1.0);
    tab_width_row.set_title("Tab Width");
    editor_group.add(&tab_width_row);

    let line_num_row = adw::SwitchRow::builder()
        .title("Show Line Numbers")
        .build();
    editor_group.add(&line_num_row);

    let term_group = adw::PreferencesGroup::builder()
        .title("Terminal & Surface Theme")
        .build();
    content_box.append(&term_group);

    let term_theme_row = adw::ComboRow::builder()
        .title("Color Palette")
        .model(&gtk::StringList::new(TERM_THEME_LABELS))
        .build();
    term_group.add(&term_theme_row);

    let term_font_row = adw::EntryRow::builder()
        .title("Terminal Font (e.g. Monospace 10)")
        .build();
    term_group.add(&term_font_row);

    let syncing_dialog = Rc::new(Cell::new(false));
    let scheme_ids = Rc::new(scheme_ids);

    let sync_controls_only: Rc<dyn Fn()> = {
        let state = Rc::clone(state);
        let syncing_dialog = Rc::clone(&syncing_dialog);
        let profile_row = profile_row.clone();
        let delete_btn = delete_btn.clone();
        let fm_plugin_row = fm_plugin_row.clone();
        let autoclose_plugin_row = autoclose_plugin_row.clone();
        let app_theme_row = app_theme_row.clone();
        let style_scheme_row = style_scheme_row.clone();
        let editor_font_row = editor_font_row.clone();
        let tab_width_row = tab_width_row.clone();
        let line_num_row = line_num_row.clone();
        let term_theme_row = term_theme_row.clone();
        let term_font_row = term_font_row.clone();
        let scheme_ids = Rc::clone(&scheme_ids);

        Rc::new(move || {
            syncing_dialog.set(true);
            let prof = state.active_profile();

            let active_idx = state
                .profile_order
                .borrow()
                .iter()
                .position(|n| n == &prof.name)
                .unwrap_or(0) as u32;
            if profile_row.selected() != active_idx {
                profile_row.set_selected(active_idx);
            }

            delete_btn.set_sensitive(prof.name != "Default" && prof.name != "VS Code Blue");

            if fm_plugin_row.is_active() != prof.file_manager_enabled {
                fm_plugin_row.set_active(prof.file_manager_enabled);
            }
            if autoclose_plugin_row.is_active() != prof.autoclose_enabled {
                autoclose_plugin_row.set_active(prof.autoclose_enabled);
            }

            let app_idx = APP_THEME_IDS
                .iter()
                .position(|&id| id == prof.app_theme)
                .unwrap_or(0) as u32;
            if app_theme_row.selected() != app_idx {
                app_theme_row.set_selected(app_idx);
            }

            let scheme_idx = scheme_ids
                .iter()
                .position(|id| id == &prof.style_scheme)
                .unwrap_or(0) as u32;
            if style_scheme_row.selected() != scheme_idx {
                style_scheme_row.set_selected(scheme_idx);
            }

            if editor_font_row.text().as_str() != prof.editor_font {
                editor_font_row.set_text(&prof.editor_font);
            }
            if tab_width_row.value() as i32 != prof.tab_width {
                tab_width_row.set_value(prof.tab_width as f64);
            }
            if line_num_row.is_active() != prof.show_line_numbers {
                line_num_row.set_active(prof.show_line_numbers);
            }

            let term_idx = TERM_THEME_IDS
                .iter()
                .position(|&id| id == prof.terminal_theme)
                .unwrap_or(0) as u32;
            if term_theme_row.selected() != term_idx {
                term_theme_row.set_selected(term_idx);
            }
            if term_font_row.text().as_str() != prof.terminal_font {
                term_font_row.set_text(&prof.terminal_font);
            }

            syncing_dialog.set(false);
        })
    };

    let refresh_profile_model_and_controls: Rc<dyn Fn()> = {
        let state = Rc::clone(state);
        let syncing_dialog = Rc::clone(&syncing_dialog);
        let profile_list_model = profile_list_model.clone();
        let sync_controls_only = Rc::clone(&sync_controls_only);
        Rc::new(move || {
            syncing_dialog.set(true);
            let order = state.profile_order.borrow().clone();
            let refs: Vec<&str> = order.iter().map(String::as_str).collect();
            profile_list_model.splice(0, profile_list_model.n_items(), &refs);
            syncing_dialog.set(false);
            sync_controls_only();
        })
    };

    let apply_dialog_changes: Rc<dyn Fn()> = {
        let state = Rc::clone(state);
        let syncing_dialog = Rc::clone(&syncing_dialog);
        let fm_plugin_row = fm_plugin_row.clone();
        let autoclose_plugin_row = autoclose_plugin_row.clone();
        let app_theme_row = app_theme_row.clone();
        let style_scheme_row = style_scheme_row.clone();
        let editor_font_row = editor_font_row.clone();
        let tab_width_row = tab_width_row.clone();
        let line_num_row = line_num_row.clone();
        let term_theme_row = term_theme_row.clone();
        let term_font_row = term_font_row.clone();
        let scheme_ids = Rc::clone(&scheme_ids);

        Rc::new(move || {
            if syncing_dialog.get() {
                return;
            }
            let active_name = state.active_profile().name;
            {
                let mut profiles = state.profiles.borrow_mut();
                if let Some(prof) = profiles.get_mut(&active_name) {
                    prof.file_manager_enabled = fm_plugin_row.is_active();
                    prof.autoclose_enabled = autoclose_plugin_row.is_active();

                    let app_idx = app_theme_row.selected() as usize;
                    if let Some(&id) = APP_THEME_IDS.get(app_idx) {
                        prof.app_theme = id.to_string();
                    }

                    let scheme_idx = style_scheme_row.selected() as usize;
                    if let Some(id) = scheme_ids.get(scheme_idx) {
                        prof.style_scheme = id.clone();
                    }

                    let e_font = editor_font_row.text().trim().to_string();
                    if !e_font.is_empty() {
                        prof.editor_font = e_font;
                    }

                    prof.tab_width = (tab_width_row.value() as i32).clamp(2, 8);
                    prof.show_line_numbers = line_num_row.is_active();

                    let term_idx = term_theme_row.selected() as usize;
                    if let Some(&id) = TERM_THEME_IDS.get(term_idx) {
                        prof.terminal_theme = id.to_string();
                    }

                    let t_font = term_font_row.text().trim().to_string();
                    if !t_font.is_empty() {
                        prof.terminal_font = t_font;
                    }
                }
            }
            state.schedule_apply_active_profile();
            state.schedule_save_profiles();
        })
    };

    {
        let state = Rc::clone(state);
        let syncing_dialog = Rc::clone(&syncing_dialog);
        let sync_controls_only = Rc::clone(&sync_controls_only);
        profile_row.connect_selected_notify(move |row| {
            if syncing_dialog.get() {
                return;
            }
            let idx = row.selected() as usize;
            let chosen = state.profile_order.borrow().get(idx).cloned();
            if let Some(name) = chosen {
                *state.active_profile_name.borrow_mut() = name.clone();
                sync_controls_only();
                state.schedule_apply_active_profile();
                state.schedule_save_profiles();
                state.append_status(&format!("Switched to profile: {name}"));
            }
        });
    }

    let create_profile_action: Rc<dyn Fn()> = {
        let state = Rc::clone(state);
        let new_prof_row = new_prof_row.clone();
        let refresh = Rc::clone(&refresh_profile_model_and_controls);
        Rc::new(move || {
            let new_name = sanitize_profile_name(&new_prof_row.text());
            if new_name.is_empty() || new_name.eq_ignore_ascii_case("general") {
                return;
            }
            let base = state.active_profile();
            let copy = ThemeProfile::new(
                new_name.clone(),
                base.app_theme,
                base.style_scheme,
                base.editor_font,
                base.terminal_theme,
                base.terminal_font,
                base.tab_width,
                base.show_line_numbers,
                base.file_manager_enabled,
                base.autoclose_enabled,
            );
            state.register_profile(copy);
            *state.active_profile_name.borrow_mut() = new_name.clone();
            new_prof_row.set_text("");

            refresh();
            state.schedule_apply_active_profile();
            state.schedule_save_profiles();
            state.append_status(&format!("Created profile: {new_name}"));
        })
    };

    {
        let create = Rc::clone(&create_profile_action);
        add_prof_btn.connect_clicked(move |_| create());
    }
    {
        let create = Rc::clone(&create_profile_action);
        new_prof_row.connect_entry_activated(move |_| create());
    }

    {
        let state = Rc::clone(state);
        let refresh = Rc::clone(&refresh_profile_model_and_controls);
        delete_btn.connect_clicked(move |_| {
            let active = state.active_profile_name.borrow().clone();
            if active == "Default" || active == "VS Code Blue" {
                return;
            }
            state.profiles.borrow_mut().remove(&active);
            state.profile_order.borrow_mut().retain(|n| n != &active);
            *state.active_profile_name.borrow_mut() = "VS Code Blue".to_string();

            refresh();
            state.schedule_apply_active_profile();
            state.schedule_save_profiles();
            state.append_status(&format!("Deleted profile: {active}"));
        });
    }

    macro_rules! bind_apply {
        ($widget:expr, $method:ident) => {{
            let apply = Rc::clone(&apply_dialog_changes);
            $widget.$method(move |_| apply());
        }};
    }

    bind_apply!(fm_plugin_row, connect_active_notify);
    bind_apply!(autoclose_plugin_row, connect_active_notify);
    bind_apply!(app_theme_row, connect_selected_notify);
    bind_apply!(style_scheme_row, connect_selected_notify);
    bind_apply!(tab_width_row, connect_value_notify);
    bind_apply!(line_num_row, connect_active_notify);
    bind_apply!(term_theme_row, connect_selected_notify);

    // Apply font rows on Enter or when valid font string is edited
    {
        let apply = Rc::clone(&apply_dialog_changes);
        editor_font_row.connect_entry_activated(move |_| apply());
    }
    {
        let apply = Rc::clone(&apply_dialog_changes);
        editor_font_row.connect_changed(move |row| {
            let txt = row.text();
            let trimmed = txt.trim();
            if trimmed.split_whitespace().last().and_then(|s| s.parse::<i32>().ok()).is_some() {
                apply();
            }
        });
    }
    {
        let apply = Rc::clone(&apply_dialog_changes);
        term_font_row.connect_entry_activated(move |_| apply());
    }
    {
        let apply = Rc::clone(&apply_dialog_changes);
        term_font_row.connect_changed(move |row| {
            let txt = row.text();
            let trimmed = txt.trim();
            if trimmed.split_whitespace().last().and_then(|s| s.parse::<i32>().ok()).is_some() {
                apply();
            }
        });
    }

    sync_controls_only();
    dialog.present();
}

pub fn open_new_file_dialog(state: &Rc<AppState>) {
    let dialog = adw::Window::builder()
        .transient_for(&state.window)
        .modal(true)
        .default_width(460)
        .default_height(330)
        .title("New File")
        .build();

    let vbox = gtk::Box::new(gtk::Orientation::Vertical, 0);
    dialog.set_content(Some(&vbox));

    let d_header = adw::HeaderBar::new();
    let create_btn = gtk::Button::with_label("Create");
    create_btn.add_css_class("suggested-action");
    d_header.pack_end(&create_btn);
    vbox.append(&d_header);

    let clamp = adw::Clamp::builder()
        .margin_top(18)
        .margin_bottom(18)
        .margin_start(18)
        .margin_end(18)
        .build();
    vbox.append(&clamp);

    let form_box = gtk::Box::new(gtk::Orientation::Vertical, 14);
    clamp.set_child(Some(&form_box));

    let group = adw::PreferencesGroup::builder()
        .title("Choose Language Format")
        .build();
    form_box.append(&group);

    let labels: Vec<&str> = LANG_FORMATS.iter().map(|f| f.label).collect();
    let combo_row = adw::ComboRow::builder()
        .title("Language")
        .model(&gtk::StringList::new(&labels))
        .selected(4)
        .build();
    group.add(&combo_row);

    let name_row = adw::EntryRow::builder()
        .title("File Name")
        .text(LANG_FORMATS[4].default_name)
        .build();
    group.add(&name_row);

    let holder_row = adw::ActionRow::builder()
        .title("Copyright Holder")
        .subtitle(format!("Copyright 2026 {}", get_copyright_holder()))
        .build();
    group.add(&holder_row);

    {
        let name_row = name_row.clone();
        combo_row.connect_selected_notify(move |row| {
            let idx = row.selected() as usize;
            if let Some(fmt) = LANG_FORMATS.get(idx) {
                name_row.set_text(fmt.default_name);
            }
        });
    }

    let do_create: Rc<dyn Fn()> = {
        let state = Rc::clone(state);
        let dialog = dialog.clone();
        let combo_row = combo_row.clone();
        let name_row = name_row.clone();

        Rc::new(move || {
            let idx = combo_row.selected() as usize;
            let chosen_fmt = LANG_FORMATS
                .get(idx)
                .copied()
                .unwrap_or(LANG_FORMATS[LANG_FORMATS.len() - 1]);

            let mut chosen_name = name_row.text().trim().to_string();
            if chosen_name.is_empty() {
                chosen_name = chosen_fmt.default_name.to_string();
            }
            if !chosen_fmt.ext.is_empty() && !chosen_name.contains('.') {
                chosen_name = format!("{chosen_name}.{}", chosen_fmt.ext);
            }

            dialog.close();

            let save_dialog = gtk::FileDialog::builder()
                .initial_name(&chosen_name)
                .build();
            let state_cb = Rc::clone(&state);
            let chosen_name_cb = chosen_name.clone();
            save_dialog.save(
                Some(&state.window),
                gio::Cancellable::NONE,
                move |res| match res {
                    Ok(target_file) => {
                        let basename = target_file
                            .basename()
                            .map(|b| b.to_string_lossy().to_string())
                            .unwrap_or_else(|| chosen_name_cb.clone());
                        let full_path = target_file
                            .path()
                            .map(|p| p.to_string_lossy().to_string())
                            .unwrap_or_else(|| basename.clone());
                        let starter_code = build_starter_content(chosen_fmt, &basename);

                        if !crate::window::write_file_contents(&target_file, &starter_code) {
                            state_cb.show_status_dialog(
                                "Create File Error",
                                "Could not write new file to disk.",
                            );
                            return;
                        }

                        state_cb.syncing_title.set(true);
                        crate::window::create_new_tab(
                            &state_cb,
                            Some(target_file),
                            &basename,
                            &starter_code,
                        );
                        state_cb.syncing_title.set(false);
                        crate::window::refresh_active_tab_state(&state_cb);
                        crate::window::sync_file_manager_dir_from_active_tab(&state_cb);
                        state_cb.save_session_now();

                        let saved_msg = format!("saved successfully ({full_path})");
                        state_cb.append_status(&saved_msg);
                        state_cb.select_bottom_tab("status");
                        state_cb.show_status_dialog(
                            "Saved",
                            &format!("saved successfully\n\n{full_path}"),
                        );
                    }
                    Err(err) => {
                        if !err.matches(gtk::DialogError::Dismissed) {
                            let msg = err.to_string();
                            state_cb.append_status(&format!("Create file error: {msg}"));
                            state_cb.show_status_dialog("Create File Error", &msg);
                        }
                    }
                },
            );
        })
    };

    {
        let create = Rc::clone(&do_create);
        create_btn.connect_clicked(move |_| create());
    }
    {
        let create = Rc::clone(&do_create);
        name_row.connect_entry_activated(move |_| create());
    }

    dialog.present();
}
