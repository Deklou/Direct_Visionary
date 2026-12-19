use std::collections::BTreeSet;

use egui::{Color32, RichText, Ui};

use super::RosterKey;

pub(super) const GLOBAL_LABEL: &str = "All fighters";

pub(super) struct Choice {
    pub key: RosterKey,
    pub fighter: String,
    pub label: String,
}

pub(super) enum Selection {
    Global,
    Fighter(RosterKey),
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw(
    ui: &mut Ui,
    id: &str,
    search: &mut String,
    current: &str,
    selected: Option<&RosterKey>,
    choices: &[Choice],
    favorites: &mut BTreeSet<String>,
    allow_global: bool,
) -> Option<Selection> {
    ui.push_id(id, |ui| {
        let picker_w = (ui.available_width() - 200.0).clamp(140.0, 260.0);
        let button = ui.add_sized(
            [picker_w, ui.spacing().interact_size.y],
            egui::Button::new(RichText::new(format!("{current}  ▾")).strong()).truncate(),
        );
        if button.clicked() {
            search.clear();
        }
        let mut picked = None;
        egui::Popup::from_toggle_button_response(&button)
            .id(ui.make_persistent_id(id))
            .width(280.0)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .layout(egui::Layout::top_down(egui::Align::Min))
            .show(|ui| {
                ui.set_width(280.0);
                let before = search.clone();
                crate::ui::search_field(ui, "fighter_search", search, "Search fighters…");
                let query = search.trim().to_lowercase();
                let searching = !query.is_empty();
                let mut entries: Vec<_> = choices.iter()
                    .filter(|entry| matches_fighter(&entry.label, &entry.fighter, &query))
                    .collect();
                entries.sort_by_cached_key(|entry| (entry.label.to_lowercase(), entry.key.clone()));
                let starred: Vec<_> = entries.iter().copied()
                    .filter(|entry| favorites.contains(&entry.fighter.to_ascii_lowercase()))
                    .collect();
                if allow_global && ui.selectable_label(selected.is_none(), GLOBAL_LABEL)
                    .on_hover_text("Edit default mechanics for fighters without an override").clicked() {
                    picked = Some(Selection::Global);
                }

                let mut scroll = egui::ScrollArea::vertical()
                    .id_salt("fighter_list")
                    .max_height(380.0)
                    .auto_shrink([false, true]);
                if button.clicked() || before != *search {
                    scroll = scroll.vertical_scroll_offset(0.0);
                }
                scroll.show(ui, |ui| {
                    if !searching || !starred.is_empty() {
                        egui::CollapsingHeader::new(format!("Favorites ({})", starred.len()))
                            .id_salt("favorites")
                            .default_open(true)
                            .open(searching.then_some(true))
                            .show_unindented(ui, |ui| {
                                if starred.is_empty() { ui.weak("Hover a fighter to add it."); }
                                for entry in starred {
                                    if draw_picker_row(ui, entry, selected, favorites) {
                                        picked = Some(Selection::Fighter(entry.key.clone()));
                                    }
                                }
                            });
                        ui.separator();
                    }
                    egui::CollapsingHeader::new(if allow_global { "Individual fighters" } else { "All fighters" })
                        .id_salt("all_fighters")
                        .default_open(true)
                        .open(searching.then_some(true))
                        .show_unindented(ui, |ui| {
                            if entries.is_empty() { ui.weak("No matching fighters"); }
                            for entry in entries {
                                if draw_picker_row(ui, entry, selected, favorites) {
                                    picked = Some(Selection::Fighter(entry.key.clone()));
                                }
                            }
                        });
                });
                if picked.is_some() {
                    ui.close();
                }
            });
        picked
    }).inner
}

fn matches_fighter(display_name: &str, fighter: &str, query: &str) -> bool {
    query.is_empty() || display_name.to_lowercase().contains(query)
        || fighter.to_lowercase().contains(query)
}

fn draw_picker_row(
    ui: &mut Ui,
    entry: &Choice,
    selected: Option<&RosterKey>,
    favorites: &mut BTreeSet<String>,
) -> bool {
    let key = entry.fighter.to_ascii_lowercase();
    let favorite = favorites.contains(&key);
    let label = entry.label.as_str();
    ui.push_id(&entry.key, |ui| {
        ui.horizontal(|ui| {
            let height = ui.spacing().interact_size.y;
            let width = (ui.available_width() - height - ui.spacing().item_spacing.x).max(1.0);
            let response = ui.add_sized(
                [width, height],
                egui::Button::selectable(selected == Some(&entry.key), label).truncate(),
            ).on_hover_text(label);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fighter_search_matches_display_and_internal_names() {
        assert!(matches_fighter("Dr. Mario", "mariod", "dr. mario"));
        assert!(matches_fighter("Dr. Mario", "mariod", "mariod"));
        assert!(matches_fighter("Dr. Mario", "mariod", "mario"));
        assert!(matches_fighter("Dr. Mario", "mariod", ""));
        assert!(!matches_fighter("Dr. Mario", "mariod", "luigi"));
    }
}
