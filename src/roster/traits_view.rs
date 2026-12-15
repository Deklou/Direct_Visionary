//! The trait editor: fighter-wide values, grouped and explained.
//!
//! Two things are always visible here because both are easy to get wrong silently:
//!
//!  * **What the value was.** Every field shows the base file's value beside the edited one,
//!    so an override is never mistaken for the game's own number.
//!  * **Who it affects.** These values are keyed by fighter and nothing below it, so a
//!    slot-backed character shares every one of them with its donor. That is stated once and
//!    prominently rather than as a per-field badge, because a badge on some fields would imply
//!    the unbadged ones are safe. None are.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;

use egui::{Color32, RichText, Ui};

use crate::mod_project::{ParamMod, ParamValue};

use super::index::RosterIndex;
use super::trait_adjustments::Audit;
use super::traits::{self, FighterTraits};
use super::RosterKey;

#[derive(Default)]
pub struct TraitsView {
    /// The entry whose traits are shown.
    selected: Option<RosterKey>,
    main_fighter_request: Option<String>,
    /// The loaded row, and which fighter it belongs to.
    loaded: Option<FighterTraits>,
    load_error: Option<String>,
    adjustment_audit: Option<Audit>,
    /// Text being typed, per field. Held apart from the committed value so a half-typed
    /// number does not get written into the project on every keystroke.
    drafts: HashMap<String, String>,
    show_all_fields: bool,
    fighter_search: String,
    filter: String,
    status: String,
}

impl TraitsView {
    /// Drop the loaded file. Called when the library changes, since a mod may now provide it.
    pub fn invalidate(&mut self) {
        self.loaded = None;
        self.load_error = None;
        self.adjustment_audit = None;
        self.drafts.clear();
    }

    /// Preselect a fighter from the main editor without resetting a manual
    /// choice or uncommitted field text on every frame.
    pub fn select_entry(&mut self, key: RosterKey) {
        if self.selected.as_ref() != Some(&key) {
            self.selected = Some(key);
            self.loaded = None;
            self.load_error = None;
            self.drafts.clear();
        }
    }

    fn pick_entry(&mut self, key: RosterKey, fighter: &str) {
        self.select_entry(key);
        self.main_fighter_request = Some(fighter.to_owned());
    }

    pub(super) fn take_main_fighter_request(&mut self) -> Option<String> {
        self.main_fighter_request.take()
    }

    pub fn ui(
        &mut self,
        ui: &mut Ui,
        roots: &[PathBuf],
        labels: &HashMap<u64, String>,
        index: &RosterIndex,
        params: &mut BTreeMap<String, ParamMod>,
        data_root: Option<&PathBuf>,
        favorites: &mut BTreeSet<String>,
    ) {
        let Some(path) = FighterTraits::locate(roots) else {
            self.draw_missing_file(ui);
            return;
        };

        // Header with picker and global controls — same group styling as the main editor
        self.draw_traits_header(ui, index, params, favorites);
        let Some(key) = self.selected.clone() else {
            egui::Frame::group(ui.style())
                .inner_margin(egui::Margin::symmetric(16, 14))
                .show(ui, |ui| {
                    ui.vertical_centered(|ui| {
                        ui.label(RichText::new("◈  Pick a character").size(13.0).strong());
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new("Choose a fighter above to edit its fighter-wide values — weight, speed, jumps, shield and more.")
                                .small()
                                .weak(),
                        );
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new("Values are per fighter, not per costume. A new character that shares a donor shares all of them.")
                                .small()
                                .weak(),
                        );
                    });
                });
            return;
        };
        let Some(entry) = index.by_key(&key) else {
            return;
        };
        let Some(fighter) = entry.fighter.clone() else {
            egui::Frame::group(ui.style())
                .inner_margin(egui::Margin::symmetric(12, 10))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.colored_label(Color32::from_rgb(240, 180, 120), "⚠");
                        ui.label(
                            RichText::new(
                                "This roster entry has no fighter behind it, so it has no fighter values to edit.",
                            )
                            .small()
                            .weak(),
                        );
                    });
                });
            return;
        };

        if !super::edit_scope::exclusive_fighter_in_roots(index, &fighter, roots, data_root) {
            self.draw_shared_notice(ui, entry.display_name.as_str(), &fighter);
            let saved = params.get(&fighter).is_some_and(|param| !traits::edits_for(param).is_empty());
            if saved && ui.button("Remove saved fighter-wide trait edits").clicked() {
                if let Some(param) = params.get_mut(&fighter) {
                    param.files.remove(traits::FIGHTER_PARAM_PATH);
                }
                self.drafts.clear();
            }
            return;
        }

        // Reload when the selection moved to a different fighter.
        if self.loaded.as_ref().map(|traits| traits.fighter.as_str()) != Some(fighter.as_str()) {
            self.drafts.clear();
            match FighterTraits::open(&path, &fighter, labels) {
                Ok(traits) => {
                    self.loaded = Some(traits);
                    self.load_error = None;
                }
                Err(error) => {
                    self.loaded = None;
                    self.load_error = Some(format!("{error:#}"));
                }
            }
        }

        if let Some(error) = &self.load_error.clone() {
            egui::Frame::group(ui.style())
                .inner_margin(egui::Margin::symmetric(10, 8))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.colored_label(Color32::from_rgb(240, 120, 120), "✘");
                        ui.label(RichText::new(error).small().weak());
                    });
                });
            return;
        }
        // Lifted out of `self` for the duration of the draw and put back below: the field
        // rows need `&mut self` for the per-field text drafts, and the loaded row at the same
        // time. Taking it is cheaper and clearer than splitting the state into two structs.
        let Some(loaded) = self.loaded.take() else {
            return;
        };

        let rows = loaded.fighter_kinds();
        if self.adjustment_audit.as_ref().is_none_or(|audit| !audit.matches(roots, &rows)) {
            self.adjustment_audit = Some(Audit::scan(
                roots,
                rows,
                index.entries.iter().filter_map(|entry| entry.fighter.clone()),
            ));
        }
        if let Some(audit) = &self.adjustment_audit {
            if let Some(notice) = audit.notice(&fighter) {
                ui.label(RichText::new(notice).small().weak());
            }
            ui.collapsing("Native adjustment audit", |ui| {
                ui.label(RichText::new(audit.summary()).small().weak());
                if ui.button("Copy audit").clicked() {
                    ui.ctx().copy_text(audit.report());
                }
            });
        }

        let edits = params.entry(fighter.clone()).or_default();
        let count = traits::edits_for(edits).len();

        // Toolbar: filter + toggles + reset — matches main editor's horizontal_wrapped toolbars
        egui::Frame::group(ui.style())
            .inner_margin(egui::Margin::symmetric(8, 6))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut self.show_all_fields, RichText::new("Show every field").small())
                        .on_hover_text(
                            "The grouped sections cover the values most edits touch. This shows all of \
                             them, including ones with no plain-language explanation.",
                        );
                    ui.separator();
                    ui.scope(|ui| {
                        ui.set_width(190.0);
                        crate::ui::search_field(ui, "traits_search", &mut self.filter, "Search values…");
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add_enabled(
                                count > 0,
                                egui::Button::new(RichText::new("  ↺ Reset all  ").small()),
                            )
                            .on_hover_text("Return every value to the game's own")
                            .clicked()
                        {
                            edits.files.remove(traits::FIGHTER_PARAM_PATH);
                            self.drafts.clear();
                            self.status = format!("{fighter} returned to the game's values.");
                        }
                        if count > 0 {
                            ui.colored_label(
                                Color32::from_rgb(240, 200, 120),
                                format!("{count} change{}", if count == 1 { "" } else { "s" }),
                            );
                        } else {
                            ui.label(RichText::new("No changes").small().weak());
                        }
                    });
                });
            });
        ui.add_space(6.0);

        // Info banner about saved/export model — uses group style like main editor banners
        ui.horizontal(|ui| {
            ui.colored_label(Color32::from_rgb(120, 185, 235), "ⓘ");
            ui.label(
                RichText::new(
                    "Edits are saved and exported as before. Live overrides are experimental and can be reset when entering a match. For reliable results, use Deploy and restart Smash; some traits are cached when the fighter is created.",
                )
                .small()
                .weak(),
            );
        });
        ui.add_space(4.0);

        let mut pending: Vec<(String, Option<ParamValue>)> = Vec::new();
        // No inner scroll: the window already scrolls vertically, and a second
        // vertical scroller inside it fights for the wheel.
        if self.show_all_fields {
            self.draw_all_fields(ui, &loaded, edits, &mut pending);
        } else {
            self.draw_sections(ui, &loaded, edits, &mut pending);
        }

        for (key, value) in pending {
            let base = loaded.get(&key).copied();
            match value {
                Some(value) => {
                    traits::record_edit(edits, &key, value, base);
                    // The committed text may spell the value differently from
                    // how it renders ("3" vs "3.0") — drop the draft so the
                    // field shows the canonical spelling next frame.
                    self.drafts.remove(&key);
                }
                None => {
                    if let Some(file) = edits.files.get_mut(traits::FIGHTER_PARAM_PATH) {
                        file.remove(&key);
                    }
                    self.drafts.remove(&key);
                }
            }
        }
        if params.get(&fighter).is_some_and(ParamMod::is_empty) {
            params.remove(&fighter);
        }
        self.loaded = Some(loaded);

        if !self.status.is_empty() {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.colored_label(Color32::from_rgb(120, 185, 235), "●");
                ui.label(RichText::new(&self.status).small().weak());
            });
        }
    }

    fn draw_traits_header(
        &mut self,
        ui: &mut Ui,
        index: &RosterIndex,
        params: &BTreeMap<String, ParamMod>,
        favorites: &mut BTreeSet<String>,
    ) {
        // Header card — uses group frame like the main sidebar headings
        egui::Frame::group(ui.style())
            .inner_margin(egui::Margin::symmetric(10, 8))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    self.draw_picker(ui, index, favorites);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let total: usize = params.values().map(|p| p.field_count()).sum();
                        if total > 0 {
                            ui.colored_label(
                                Color32::from_rgb(240, 200, 120),
                                format!("{total} edited"),
                            );
                        }
                        ui.label(
                            RichText::new(format!("{} fighter(s) have edits", params.len()))
                                .small()
                                .weak(),
                        );
                    });
                });
            });
        ui.add_space(6.0);
    }

    fn draw_missing_file(&mut self, ui: &mut Ui) {
        ui.add_space(8.0);
        egui::Frame::group(ui.style())
            .inner_margin(egui::Margin::symmetric(14, 12))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.colored_label(Color32::from_rgb(230, 180, 80), RichText::new("⚠").size(18.0));
                    ui.label(RichText::new("No fighter values file found").heading());
                });
                ui.add_space(6.0);
                ui.label(
                    RichText::new(format!(
                        "Weight, gravity, speeds, and the rest live in one shared file, {}. Dump the \
                         fighter/common folder along with the rest of fighter/ to edit them.",
                        traits::FIGHTER_PARAM_PATH
                    ))
                    .small(),
                );
                ui.add_space(6.0);
                ui.label(
                    RichText::new(
                        "This file is fighter/common/param/fighter_param.prc. Without it, trait edits cannot be loaded or exported \
                         — the project will keep them, but the export will note which values could not be written.",
                    )
                    .small()
                    .weak(),
                );
            });
    }

    /// The one notice that matters for a slot-backed character.
    fn draw_shared_notice(&self, ui: &mut Ui, display_name: &str, donor: &str) {
        egui::Frame::group(ui.style())
            .inner_margin(egui::Margin::symmetric(10, 8))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.colored_label(Color32::from_rgb(240, 200, 120), "⚠");
                    ui.label(
                        RichText::new(format!(
                            "Traits unavailable for {display_name}: {donor} is shared or its costume ownership is unverified."
                        ))
                        .strong(),
                    );
                });
                ui.add_space(2.0);
                ui.label(
                    RichText::new(
                        "The game stores these values per fighter, not per costume. Editing, live application and export are blocked until the fighter has one verified owner. Saved values are preserved.",
                    )
                    .small()
                    .weak(),
                );
            });
        ui.add_space(6.0);
    }

    fn draw_sections(
        &mut self,
        ui: &mut Ui,
        loaded: &FighterTraits,
        edits: &ParamMod,
        pending: &mut Vec<(String, Option<ParamValue>)>,
    ) {
        let filter = self.filter.to_lowercase();
        let mut any_visible = false;
        for section in traits::SECTIONS {
            let matching: Vec<&traits::TraitField> = section
                .fields
                .iter()
                .filter(|field| {
                    filter.is_empty()
                        || field.key.to_lowercase().contains(&filter)
                        || field.label.to_lowercase().contains(&filter)
                })
                .collect();
            if matching.is_empty() {
                continue;
            }
            any_visible = true;
            egui::Frame::group(ui.style())
                .inner_margin(egui::Margin::symmetric(10, 8))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(section.title).size(12.0).strong());
                        let edited_in_section = matching
                            .iter()
                            .filter(|f| traits::edits_for(edits).contains_key(f.key))
                            .count();
                        if edited_in_section > 0 {
                            ui.colored_label(
                                Color32::from_rgb(240, 200, 120),
                                format!("{edited_in_section} edited"),
                            );
                        }
                    });
                    ui.label(RichText::new(section.description).small().weak());
                    ui.add_space(6.0);
                    ui.separator();
                    ui.add_space(4.0);
                    for field in matching {
                        self.draw_field(
                            ui,
                            loaded,
                            edits,
                            field.key,
                            field.label,
                            Some(field.description),
                            pending,
                        );
                        ui.add_space(2.0);
                    }
                });
            ui.add_space(8.0);
        }
        if !any_visible && !filter.is_empty() {
            ui.add_space(12.0);
            ui.vertical_centered(|ui| {
                ui.label(RichText::new(format!("No fields match \"{}\"", self.filter)).weak());
                ui.label(
                    RichText::new("Try a shorter term or clear the filter.")
                        .small()
                        .weak(),
                );
            });
        }
    }

    fn draw_all_fields(
        &mut self,
        ui: &mut Ui,
        loaded: &FighterTraits,
        edits: &ParamMod,
        pending: &mut Vec<(String, Option<ParamValue>)>,
    ) {
        let filter = self.filter.to_lowercase();
        let keys: Vec<String> = loaded
            .values()
            .iter()
            .map(|value| value.key.clone())
            .filter(|key| filter.is_empty() || key.to_lowercase().contains(&filter))
            .collect();
        egui::Frame::group(ui.style())
            .inner_margin(egui::Margin::symmetric(10, 8))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("All fields").strong());
                    ui.label(
                        RichText::new(format!("{} field(s)", keys.len()))
                            .small()
                            .weak(),
                    );
                });
                ui.add_space(6.0);
                for key in keys {
                    self.draw_field(ui, loaded, edits, &key, &key, None, pending);
                    ui.add_space(1.0);
                }
            });
    }

    // One row needs ui, data, edits, key, label, description, draft state,
    // and the pending queue — the traversal bundle again, not a real smell.
    #[allow(clippy::too_many_arguments)]
    fn draw_field(
        &mut self,
        ui: &mut Ui,
        loaded: &FighterTraits,
        edits: &ParamMod,
        key: &str,
        label: &str,
        description: Option<&str>,
        pending: &mut Vec<(String, Option<ParamValue>)>,
    ) {
        let Some(base) = loaded.get(key).copied() else {
            return;
        };
        let edited = traits::edits_for(edits).get(key).copied();
        let current = edited.unwrap_or(base);
        let is_edited = edited.is_some();
        let multiplier = self.adjustment_audit.as_ref()
            .and_then(|audit| audit.multiplier(&loaded.fighter, key));

        let bg = if is_edited {
            Color32::from_rgb(42, 40, 32)
        } else {
            ui.visuals().faint_bg_color
        };
        let stroke = if is_edited {
            Color32::from_rgb(80, 70, 40)
        } else {
            ui.visuals().widgets.noninteractive.bg_stroke.color
        };
        egui::Frame::new()
            .fill(bg)
            .corner_radius(4)
            .inner_margin(egui::Margin::symmetric(8, 5))
            .stroke(egui::Stroke::new(1.0, stroke))
            .show(ui, |ui| {
                let original_effective = multiplier.and_then(|m| effective_value(base, m));
                ui.horizontal_wrapped(|ui| {
                    let draft_value = trait_column(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            let name = ui.label(RichText::new(label).small().strong().color(if is_edited {
                                Color32::from_rgb(240, 200, 120)
                            } else {
                                ui.visuals().text_color()
                            }));
                            if let Some(description) = description {
                                name.on_hover_text(description);
                            }
                            if let Some(desc) = description {
                                ui.label(RichText::new("ⓘ").small().weak()
                                    .color(Color32::from_rgb(120, 140, 170)))
                                    .on_hover_text(desc);
                            }
                        });
                        ui.add_space(4.0);
                        let draft = self.drafts.entry(key.to_string())
                            .or_insert_with(|| render(current));
                        let resp = ui.add_sized(
                            [TRAIT_VALUE_WIDTH, ui.spacing().interact_size.y],
                            egui::TextEdit::singleline(draft)
                                .desired_width(TRAIT_VALUE_WIDTH)
                                .font(egui::TextStyle::Monospace),
                        );
                        if resp.lost_focus() || resp.ctx.input(|i| i.key_pressed(egui::Key::Enter)) {
                            match parse(draft, base) {
                                Some(value) if Some(value) != edited.or(Some(base)) => {
                                    pending.push((key.to_string(), Some(value)));
                                }
                                _ => *draft = render(current),
                            }
                        }
                        parse(draft, base)
                    }).inner;

                    let effective_color = Color32::from_rgb(120, 185, 235);
                    let original_color = ui.visuals().weak_text_color();
                    if let Some(m) = multiplier.filter(|_| original_effective.is_some()) {
                        draw_readonly_value(
                            ui, "Effective value",
                            draft_value.and_then(|raw| effective_value(raw, m)),
                            effective_color,
                            &format!("Current raw value × {m} (native adjustment, 13.0.5). The raw value is saved."),
                        );
                    }
                    if is_edited {
                        draw_readonly_value(ui, "Original value", Some(base), original_color,
                            "Raw value from the game's parameter file before the project override.");
                        if let (Some(m), Some(value)) = (multiplier, original_effective) {
                            draw_readonly_value(ui, "Original effective value", Some(value),
                                effective_color,
                                &format!("Original raw value × {m} (native adjustment, 13.0.5)."));
                        }
                        ui.vertical(|ui| {
                            ui.label(RichText::new("edited").small().strong()
                                .color(Color32::from_rgb(240, 200, 120)));
                            ui.add_space(4.0);
                            if ui.small_button(RichText::new(" ↺ ").small())
                                .on_hover_text("Return to the game's value")
                                .clicked()
                            {
                                pending.push((key.to_string(), None));
                            }
                        });
                    }
                });
            });
    }

    fn draw_picker(&mut self, ui: &mut Ui, index: &RosterIndex, favorites: &mut BTreeSet<String>) {
        let current = self.selected.as_ref().and_then(|key| index.by_key(key))
            .map(|entry| entry.display_name.as_str()).unwrap_or("Select a character");
        let picker_w = (ui.available_width() - 200.0).clamp(140.0, 260.0);
        let button = ui.add_sized(
            [picker_w, ui.spacing().interact_size.y],
            egui::Button::new(RichText::new(format!("{current}  ▾")).strong()).truncate(),
        );
        if button.clicked() {
            self.fighter_search.clear();
        }
        let mut picked = None;
        egui::Popup::from_toggle_button_response(&button)
            .id(ui.make_persistent_id("traits_character_picker"))
            .width(280.0)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .layout(egui::Layout::top_down(egui::Align::Min))
            .show(|ui| {
                ui.set_width(280.0);
                let before = self.fighter_search.clone();
                crate::ui::search_field(ui, "traits_fighter_search", &mut self.fighter_search, "Search fighters…");
                let query = self.fighter_search.trim().to_lowercase();
                let searching = !query.is_empty();
                let mut entries: Vec<_> = index.sorted().into_iter()
                    .filter(|entry| entry.fighter.as_deref().is_some_and(|fighter|
                        matches_fighter(&entry.display_name, fighter, &query)))
                    .collect();
                entries.sort_by_cached_key(|entry| (entry.display_name.to_lowercase(), entry.key.clone()));
                let starred: Vec<_> = entries.iter().copied().filter(|entry|
                    entry.fighter.as_deref().is_some_and(|fighter| favorites.contains(&fighter.to_ascii_lowercase())))
                    .collect();

                let mut scroll = egui::ScrollArea::vertical()
                    .id_salt("traits_fighter_list")
                    .max_height(380.0)
                    .auto_shrink([false, true]);
                if button.clicked() || before != self.fighter_search {
                    scroll = scroll.vertical_scroll_offset(0.0);
                }
                scroll.show(ui, |ui| {
                    if !searching || !starred.is_empty() {
                        egui::CollapsingHeader::new(format!("Favorites ({})", starred.len()))
                            .id_salt("traits_favorites")
                            .default_open(true)
                            .open(searching.then_some(true))
                            .show_unindented(ui, |ui| {
                                if starred.is_empty() { ui.weak("Hover a fighter to add it."); }
                                for entry in starred {
                                    if draw_picker_row(ui, entry, self.selected.as_ref(), favorites) {
                                        picked = Some(entry.key.clone());
                                    }
                                }
                            });
                        ui.separator();
                    }
                    egui::CollapsingHeader::new("All fighters")
                        .id_salt("traits_all_fighters")
                        .default_open(true)
                        .open(searching.then_some(true))
                        .show_unindented(ui, |ui| {
                            if entries.is_empty() { ui.weak("No matching fighters"); }
                            for entry in entries {
                                if draw_picker_row(ui, entry, self.selected.as_ref(), favorites) {
                                    picked = Some(entry.key.clone());
                                }
                            }
                        });
                });
                if picked.is_some() {
                    ui.close();
                }
            });
        if let Some(key) = picked {
            if let Some(fighter) = index.by_key(&key).and_then(|entry| entry.fighter.as_deref()) {
                self.pick_entry(key, fighter);
            }
        }
    }
}

fn matches_fighter(display_name: &str, fighter: &str, query: &str) -> bool {
    query.is_empty() || display_name.to_lowercase().contains(query)
        || fighter.to_lowercase().contains(query)
}

fn draw_picker_row(
    ui: &mut Ui,
    entry: &super::RosterEntry,
    selected: Option<&RosterKey>,
    favorites: &mut BTreeSet<String>,
) -> bool {
    let Some(fighter) = entry.fighter.as_deref() else { return false; };
    let key = fighter.to_ascii_lowercase();
    let favorite = favorites.contains(&key);
    let mut label = entry.display_name.clone();
    if entry.backing.shares_engine_fighter() {
        label.push_str("  ◈ costume");
    }
    ui.push_id(&entry.key, |ui| {
        ui.horizontal(|ui| {
            let height = ui.spacing().interact_size.y;
            let width = (ui.available_width() - height - ui.spacing().item_spacing.x).max(1.0);
            let response = ui.add_sized(
                [width, height],
                egui::Button::selectable(selected == Some(&entry.key), &label).truncate(),
            ).on_hover_text(&label);
            let (rect, star) = ui.allocate_exact_size(egui::vec2(height, height), egui::Sense::click());
            if favorite || response.hovered() || star.hovered() || star.has_focus() {
                ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER,
                    if favorite { "★" } else { "☆" }, egui::FontId::proportional(14.0),
                    if favorite { Color32::from_rgb(235, 190, 90) } else { ui.visuals().text_color() });
            }
            if star.clicked() {
                if favorite { favorites.remove(&key); } else { favorites.insert(key); }
                ui.ctx().request_repaint();
            }
            star.on_hover_text(if favorite { "Remove from favorites" } else { "Add to favorites" });
            response.clicked()
        }).inner
    }).inner
}

const TRAIT_VALUE_WIDTH: f32 = 124.0;

fn trait_column<R>(ui: &mut Ui, draw: impl FnOnce(&mut Ui) -> R) -> egui::InnerResponse<R> {
    let height = 2.0 * ui.spacing().interact_size.y + ui.spacing().item_spacing.y + 4.0;
    ui.allocate_ui_with_layout(
        egui::vec2(TRAIT_VALUE_WIDTH, height),
        egui::Layout::top_down(egui::Align::Min),
        |ui| {
            ui.set_width(TRAIT_VALUE_WIDTH);
            draw(ui)
        },
    )
}

fn effective_value(raw: ParamValue, multiplier: f32) -> Option<ParamValue> {
    let ParamValue::Float(raw) = raw else { return None; };
    let effective = raw * multiplier;
    effective.is_finite().then_some(ParamValue::Float(effective))
}

/// Read-only counterpart of the editable value, with the same field geometry.
fn draw_readonly_value(ui: &mut Ui, label: &str, value: Option<ParamValue>, color: Color32, tooltip: &str) {
    trait_column(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(label).small().strong().color(color))
                .on_hover_text(tooltip);
        });
        ui.add_space(4.0);
        let mut text = value.map(render).unwrap_or_else(|| "—".into());
        ui.add_sized(
            [TRAIT_VALUE_WIDTH, ui.spacing().interact_size.y],
            egui::TextEdit::singleline(&mut text)
                .desired_width(TRAIT_VALUE_WIDTH)
                .font(egui::TextStyle::Monospace)
                .text_color(color)
                .interactive(false),
        ).on_hover_text(tooltip);
    });
}

/// How a value is shown and typed.
fn render(value: ParamValue) -> String {
    match value {
        ParamValue::Bool(flag) => flag.to_string(),
        ParamValue::Float(number) => {
            if number.fract() == 0.0 {
                format!("{number:.1}")
            } else {
                format!("{number}")
            }
        }
        ParamValue::I8(number) => number.to_string(),
        ParamValue::U8(number) => number.to_string(),
        ParamValue::I16(number) => number.to_string(),
        ParamValue::U16(number) => number.to_string(),
        ParamValue::I32(number) => number.to_string(),
        ParamValue::U32(number) => number.to_string(),
        ParamValue::Hash(raw) => format!("{raw:#x}"),
    }
}

/// Parse typed text back into the type the field already holds.
///
/// The base value decides the type rather than the text: typing `3` into a decimal field means
/// `3.0`, not an integer that a later write would have to guess about.
fn parse(text: &str, base: ParamValue) -> Option<ParamValue> {
    let text = text.trim();
    Some(match base {
        ParamValue::Bool(_) => ParamValue::Bool(match text.to_ascii_lowercase().as_str() {
            "true" | "yes" | "on" | "1" => true,
            "false" | "no" | "off" | "0" => false,
            _ => return None,
        }),
        ParamValue::Float(_) => ParamValue::Float(text.parse().ok()?),
        ParamValue::I8(_) => ParamValue::I8(text.parse().ok()?),
        ParamValue::U8(_) => ParamValue::U8(text.parse().ok()?),
        ParamValue::I16(_) => ParamValue::I16(text.parse().ok()?),
        ParamValue::U16(_) => ParamValue::U16(text.parse().ok()?),
        ParamValue::I32(_) => ParamValue::I32(text.parse().ok()?),
        ParamValue::U32(_) => ParamValue::U32(text.parse().ok()?),
        ParamValue::Hash(_) => {
            let raw = text.strip_prefix("0x").unwrap_or(text);
            ParamValue::Hash(u64::from_str_radix(raw, 16).ok()?)
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_manual_picks_request_main_editor_navigation() {
        let mut view = TraitsView::default();
        view.select_entry(RosterKey::fighter("mario"));
        assert_eq!(view.take_main_fighter_request(), None);
        view.pick_entry(RosterKey::fighter("mariod"), "mariod");
        assert_eq!(view.selected, Some(RosterKey::fighter("mariod")));
        assert_eq!(view.take_main_fighter_request().as_deref(), Some("mariod"));
        assert_eq!(view.take_main_fighter_request(), None);
        view.select_entry(RosterKey::fighter("koopa"));
        assert_eq!(view.take_main_fighter_request(), None);
        view.pick_entry(RosterKey::fighter("koopa"), "koopa");
        assert_eq!(view.take_main_fighter_request().as_deref(), Some("koopa"));
    }

    #[test]
    fn fighter_search_matches_display_and_internal_names() {
        assert!(matches_fighter("Dr. Mario", "mariod", "dr. mario"));
        assert!(matches_fighter("Dr. Mario", "mariod", "mariod"));
        assert!(matches_fighter("Dr. Mario", "mariod", "mario"));
        assert!(matches_fighter("Dr. Mario", "mariod", ""));
        assert!(!matches_fighter("Dr. Mario", "mariod", "luigi"));
    }

    #[test]
    fn current_and_original_effective_values_use_their_own_raw_value() {
        let factor = 0.7942;
        let base = ParamValue::Float(1.155);
        let draft = parse("1.11", base).unwrap();
        let Some(ParamValue::Float(current)) = effective_value(draft, factor) else { panic!("missing current value"); };
        let Some(ParamValue::Float(original)) = effective_value(base, factor) else { panic!("missing original value"); };
        assert!((current - 0.881562).abs() < 1e-6);
        assert!((original - 0.917301).abs() < 1e-6);
        assert_eq!(effective_value(ParamValue::I32(1), factor), None);
        assert_eq!(effective_value(ParamValue::Float(f32::NAN), factor), None);
        assert_eq!(effective_value(base, f32::INFINITY), None);
    }

    #[test]
    fn external_selection_keeps_drafts_for_the_same_fighter() {
        let mut view = TraitsView::default();
        view.select_entry(RosterKey::fighter("koopa"));
        view.drafts.insert("weight".to_string(), "pending".to_string());
        view.select_entry(RosterKey::fighter("koopa"));
        assert_eq!(view.selected, Some(RosterKey::fighter("koopa")));
        assert_eq!(view.drafts.get("weight").map(String::as_str), Some("pending"));

        view.select_entry(RosterKey::fighter("mario"));
        assert_eq!(view.selected, Some(RosterKey::fighter("mario")));
        assert!(view.drafts.is_empty());
    }

    /// The typed text is interpreted as the field's own type, not guessed from the text. `3`
    /// in a decimal field is `3.0`; an integer there would have to be re-guessed on write.
    #[test]
    fn typed_text_takes_the_type_of_the_field_it_is_typed_into() {
        assert_eq!(
            parse("3", ParamValue::Float(1.0)),
            Some(ParamValue::Float(3.0))
        );
        assert_eq!(parse("3", ParamValue::I32(1)), Some(ParamValue::I32(3)));
        assert_eq!(parse("3.5", ParamValue::I32(1)), None);
    }

    #[test]
    fn yes_no_fields_accept_the_words_people_type() {
        for text in ["true", "yes", "on", "1"] {
            assert_eq!(
                parse(text, ParamValue::Bool(false)),
                Some(ParamValue::Bool(true))
            );
        }
        for text in ["false", "no", "off", "0"] {
            assert_eq!(
                parse(text, ParamValue::Bool(true)),
                Some(ParamValue::Bool(false))
            );
        }
        assert_eq!(parse("maybe", ParamValue::Bool(true)), None);
    }

    /// A value has to survive being shown and typed back unchanged, or every field would
    /// register as edited the moment it is focused.
    #[test]
    fn every_value_type_round_trips_through_its_own_display() {
        let values = [
            ParamValue::Float(98.0),
            ParamValue::Float(0.10978),
            ParamValue::I32(-3),
            ParamValue::I8(-128),
            ParamValue::U8(255),
            ParamValue::I16(-32768),
            ParamValue::U16(65535),
            ParamValue::U32(4_000_000_000),
            ParamValue::Bool(true),
            ParamValue::Hash(0x1234abcd),
        ];
        for value in values {
            assert_eq!(parse(&render(value), value), Some(value), "{value:?}");
        }
    }
}
