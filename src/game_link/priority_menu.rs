use super::priorities::{self, Choice, Priorities};
use std::path::{Path, PathBuf};

#[derive(Default)]
pub(super) struct Menu {
    pub choices: Vec<Choice>,
    edit: Option<Edit>,
    error: Option<String>,
}

struct Edit {
    path: PathBuf,
    previous: Priorities,
    draft: Priorities,
}

fn path() -> Result<PathBuf, String> {
    let sd = crate::scratch_dirs::emulator_sd_root().ok_or("Emulator SD folder not found")?;
    let folder = sd.join("slight");
    if !folder.is_dir() || !folder.canonicalize().map_err(|e| e.to_string())?
        .starts_with(sd.canonicalize().map_err(|e| e.to_string())?) {
        return Err("Check the selected SD folder before saving priorities".into());
    }
    Ok(sd.join(priorities::FILE))
}

fn save(file: &Path, previous: &Priorities, next: &Priorities) -> anyhow::Result<()> {
    use std::io::Write;
    let bytes = serde_json::to_vec_pretty(next)?;
    anyhow::ensure!(bytes.len() <= priorities::MAX_BYTES, "Priority file exceeds 256 KiB");
    let mut temp = tempfile::NamedTempFile::new_in(file.parent().unwrap())?;
    temp.write_all(&bytes)?;
    temp.as_file().sync_all()?;
    let current = priorities::read(file).map_err(anyhow::Error::msg)?;
    anyhow::ensure!(&current == previous, "Priorities changed on disk. Reload before saving.");
    temp.persist(file)?;
    Ok(())
}

impl Menu {
    pub fn show(&mut self, ui: &mut egui::Ui) {
        if self.choices.is_empty() { return; }
        ui.collapsing(format!("Conflict priorities ({})", self.choices.len()), |ui| {
            ui.label("Changes apply on the next Smash start, even without Visionary. Changed operations require a new choice.");
            if (self.edit.is_none() && self.error.is_none()) || ui.button("Reload saved choices").clicked() {
                match path().and_then(|path| priorities::read(&path).map(|previous| Edit {
                    path, draft: previous.clone(), previous,
                })) {
                    Ok(edit) => { self.edit = Some(edit); self.error = None; }
                    Err(e) => { self.error = Some(e); self.edit = None; }
                }
            }
            if let Some(edit) = &mut self.edit {
                egui::ScrollArea::vertical().id_salt("priorities").max_height(240.).show(ui, |ui| {
                    for choice in &self.choices {
                        ui.push_id(&choice.key, |ui| {
                            ui.strong(&choice.target);
                            let active = choice.applied.as_ref().and_then(|id| choice.options.get(id));
                            ui.weak(format!("At startup · {}", active.map_or("no priority",String::as_str)));
                            if ui.radio(!edit.draft.contains_key(&choice.key),"Keep no priority").clicked() {
                                edit.draft.remove(&choice.key);
                            }
                            for (id, label) in &choice.options {
                                if ui.radio(edit.draft.get(&choice.key) == Some(id),label.as_str()).clicked() {
                                    edit.draft.insert(choice.key.clone(),id.clone());
                                }
                            }
                            ui.separator();
                        });
                    }
                });
                ui.weak(edit.path.display().to_string());
                if ui.add_enabled(edit.draft != edit.previous, egui::Button::new("Save for next start")).clicked() {
                    let result = path().and_then(|current| {
                        if current != edit.path { return Err("SD folder changed. Reload first.".into()); }
                        save(&edit.path, &edit.previous, &edit.draft).map_err(|e| e.to_string())
                    });
                    match result {
                        Ok(()) => { edit.previous = edit.draft.clone(); self.error = None; }
                        Err(e) => self.error = Some(e),
                    }
                }
                if self.choices.iter().any(|c| edit.previous.get(&c.key) != c.applied.as_ref()) {
                    ui.label("Saved. Restart Smash to load the new priorities.");
                }
            }
            if let Some(e) = &self.error { ui.colored_label(ui.visuals().error_fg_color, e); }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn saving_priorities_preserves_other_choices_and_refuses_external_edits() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("choices.json");
        let empty = Priorities::new();
        let first = Priorities::from([("a".into(),"1".into())]);
        save(&file,&empty,&first).unwrap();
        let mut next = first.clone();
        next.insert("b".into(),"2".into());
        save(&file,&first,&next).unwrap();
        assert!(save(&file,&first,&empty).is_err());
        assert_eq!(priorities::read(&file).unwrap(),next);
        std::fs::write(&file,b"{").unwrap();
        assert!(save(&file,&empty,&first).is_err());
        assert_eq!(std::fs::read(&file).unwrap(),b"{");
    }
}
