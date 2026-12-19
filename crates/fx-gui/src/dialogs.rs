//! The windows that stop to ask something.

use eframe::egui::{self, Button, Color32, CornerRadius, Frame, Key, Margin, RichText, Stroke, TextEdit};

use crate::app::{App, Modal};
use crate::model::{
    BackupForm, CLUSTER_CHOICES, ChangesForm, ChangesStep, FormatForm, LabelForm, MountChoices, RestoreForm,
};
use crate::theme::Palette;

/// What a window decided this frame.
enum Outcome {
    Open,
    Cancel,
    Accept,
}

/// What the window for the changes kept in try-out mode decided this frame.
enum ChangesAction {
    Stay,
    Close,
    Review,
    Apply,
    Discard,
}

pub fn modals(app: &mut App, ctx: &egui::Context) {
    let Some(modal) = app.modal.take() else { return };
    let p = app.palette;

    let back = match modal {
        Modal::Confirm { title, message, then } => match confirm(ctx, &p, &title, &message) {
            Some(yes) => {
                app.answer(then, yes);
                None
            }
            None => Some(Modal::Confirm { title, message, then }),
        },
        Modal::Error(message) => (!notice(ctx, &p, "freeXplorer-rs", &message, true)).then_some(Modal::Error(message)),
        Modal::Text { title, text } => (!notice(ctx, &p, &title, &text, false)).then_some(Modal::Text { title, text }),
        Modal::Format { mut form, key } => match format_window(ctx, &p, &mut form) {
            Outcome::Open => Some(Modal::Format { form, key }),
            Outcome::Cancel => None,
            Outcome::Accept => {
                app.format_accepted(key, &form);
                None
            }
        },
        Modal::Backup { mut form, key } => match backup_window(ctx, &p, &mut form) {
            Outcome::Open => Some(Modal::Backup { form, key }),
            Outcome::Cancel => None,
            Outcome::Accept => {
                app.backup_accepted(key, &form);
                None
            }
        },
        Modal::Restore(mut form) => match restore_window(ctx, &p, &mut form) {
            Outcome::Open => Some(Modal::Restore(form)),
            Outcome::Cancel => None,
            Outcome::Accept => {
                app.restore_accepted(&form);
                None
            }
        },
        Modal::MountOptions(mut choices) => match mount_options_window(ctx, &p, &mut choices) {
            Outcome::Open => Some(Modal::MountOptions(choices)),
            Outcome::Cancel => None,
            Outcome::Accept => {
                app.mount_options_accepted(&choices);
                None
            }
        },
        Modal::Label(mut form) => match label_window(ctx, &p, &mut form) {
            Outcome::Open => Some(Modal::Label(form)),
            Outcome::Cancel => None,
            Outcome::Accept => {
                app.label_accepted(&form);
                None
            }
        },
        Modal::Changes(mut form) => match changes_window(ctx, &p, &mut form) {
            ChangesAction::Stay => Some(Modal::Changes(form)),
            ChangesAction::Close => None,
            ChangesAction::Review => {
                app.changes_review(&form);
                None
            }
            ChangesAction::Apply => {
                app.changes_apply(&form);
                None
            }
            ChangesAction::Discard => {
                app.changes_discard(&form);
                None
            }
        },
    };
    // a window that opened another one in answering keeps the new one
    if app.modal.is_none() {
        app.modal = back;
    }
}

fn frame(p: &Palette) -> Frame {
    Frame::new()
        .fill(p.window)
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(20))
}

/// The buttons along the bottom, pushed to the right and no taller than they need to be.
fn button_row(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), 30.0),
        egui::Layout::right_to_left(egui::Align::Center),
        add,
    );
}
fn escape(ctx: &egui::Context) -> bool {
    ctx.input(|i| i.key_pressed(Key::Escape))
}

fn heading(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).strong().size(17.0));
}

fn muted(ui: &mut egui::Ui, p: &Palette, text: &str) {
    ui.label(RichText::new(text).color(p.muted).size(12.0));
}

fn boxed(ui: &mut egui::Ui, fill: Color32, stroke: Color32, text: &str) {
    Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0, stroke))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(text);
        });
}

fn danger_button(ui: &mut egui::Ui, p: &Palette, text: &str, enabled: bool) -> bool {
    ui.add_enabled(
        enabled,
        Button::new(RichText::new(text.to_string()).color(Color32::WHITE).strong())
            .fill(p.danger)
            .min_size(egui::vec2(90.0, 0.0)),
    )
    .clicked()
}

fn accent_button(ui: &mut egui::Ui, p: &Palette, text: &str, enabled: bool) -> bool {
    ui.add_enabled(
        enabled,
        Button::new(RichText::new(text.to_string()).color(Color32::WHITE).strong())
            .fill(p.accent)
            .min_size(egui::vec2(110.0, 0.0)),
    )
    .clicked()
}

fn dialog<R>(ctx: &egui::Context, p: &Palette, width: f32, content: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Modal::new(egui::Id::unique("freexplorer-dialog"))
        .frame(frame(p))
        .show(ctx, |ui| {
            ui.set_width(width);
            content(ui)
        })
        .inner
}

/// Yes or no. None while it's still open.
fn confirm(ctx: &egui::Context, p: &Palette, title: &str, message: &str) -> Option<bool> {
    let mut answer = None;
    dialog(ctx, p, 460.0, |ui| {
        heading(ui, title);
        ui.add_space(8.0);
        ui.label(message);
        ui.add_space(14.0);
        button_row(ui, |ui| {
            if ui.add(Button::new("Yes").min_size(egui::vec2(80.0, 0.0))).clicked() {
                answer = Some(true);
            }
            if ui.add(Button::new("No").min_size(egui::vec2(80.0, 0.0))).clicked() {
                answer = Some(false);
            }
        });
    });
    if answer.is_none() && escape(ctx) {
        answer = Some(false);
    }
    answer
}

/// A message with an OK button. True once it's been dismissed.
fn notice(ctx: &egui::Context, p: &Palette, title: &str, text: &str, error: bool) -> bool {
    let mut done = false;
    dialog(ctx, p, if error { 460.0 } else { 560.0 }, |ui| {
        heading(ui, title);
        ui.add_space(8.0);
        if error {
            ui.label(RichText::new(text).color(p.error));
        } else {
            egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                ui.label(text);
            });
        }
        ui.add_space(14.0);
        button_row(ui, |ui| {
            if ui.add(Button::new("OK").min_size(egui::vec2(80.0, 0.0))).clicked() {
                done = true;
            }
            if !error && ui.button("Copy").clicked() {
                ui.ctx().copy_text(text.to_string());
            }
        });
    });
    done || escape(ctx)
}

fn confirm_line(ui: &mut egui::Ui, p: &Palette, phrase: &str, text: &mut String) {
    ui.add_space(12.0);
    ui.horizontal_wrapped(|ui| {
        ui.label("To continue, type");
        ui.label(RichText::new(phrase).strong());
        ui.label("below.");
    });
    ui.add(TextEdit::singleline(text).desired_width(f32::INFINITY));
    let _ = p;
}

fn format_window(ctx: &egui::Context, p: &Palette, form: &mut FormatForm) -> Outcome {
    let mut outcome = Outcome::Open;
    dialog(ctx, p, 520.0, |ui| {
        heading(ui, &form.heading());
        ui.add_space(10.0);
        boxed(ui, p.danger_background, p.danger_border, form.warning());
        ui.add_space(12.0);

        if form.show_modes() {
            if ui.radio(!form.compat_only, "Format the drive").clicked() {
                form.compat_only = false;
            }
            ui.horizontal(|ui| {
                ui.add_space(22.0);
                muted(ui, p, "Content and the Xbox 1 Compatibility partition, plus the system partitions if the drive doesn't have them. Tick what you want below.");
            });
            if ui
                .radio(form.compat_only, "Only the Xbox 1 Compatibility partition")
                .clicked()
            {
                form.compat_only = true;
            }
            ui.horizontal(|ui| {
                ui.add_space(22.0);
                muted(
                    ui,
                    p,
                    "Creates it if the drive hasn't got one, or erases it and makes it again. Nothing else is touched.",
                );
            });
            if form.compat_only {
                ui.label(RichText::new(form.compat_note()).strong());
            }
            ui.add_space(8.0);
        }

        if form.show_choices() {
            for choice in &mut form.choices {
                Frame::new()
                    .fill(p.card)
                    .stroke(Stroke::new(1.0, p.border))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.checkbox(&mut choice.selected, RichText::new(&choice.name).strong());
                                muted(ui, p, &choice.description);
                            });
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                muted(ui, p, &choice.size_text());
                            });
                        });
                    });
            }
        }

        if form.show_content_options() {
            ui.add_space(8.0);
            egui::Grid::new("format-options")
                .num_columns(2)
                .spacing([16.0, 8.0])
                .show(ui, |ui| {
                    ui.label("Cluster size");
                    egui::ComboBox::from_id_salt("cluster")
                        .selected_text(CLUSTER_CHOICES[form.cluster].0)
                        .show_ui(ui, |ui| {
                            for (i, (text, _)) in CLUSTER_CHOICES.iter().enumerate() {
                                ui.selectable_value(&mut form.cluster, i, *text);
                            }
                        });
                    ui.end_row();

                    if form.show_choices() {
                        ui.checkbox(&mut form.limit_content, "Limit Content to (GB)");
                        ui.add_enabled(
                            form.limit_content,
                            TextEdit::singleline(&mut form.content_gigabytes).desired_width(100.0),
                        );
                        ui.end_row();
                    }

                    ui.label("Volume label");
                    ui.add(
                        TextEdit::singleline(&mut form.label)
                            .desired_width(f32::INFINITY)
                            .char_limit(30),
                    );
                    ui.end_row();
                });
        }
        if let Some(problem) = form.content_size_problem() {
            ui.label(RichText::new(problem).color(p.error));
        }
        if let Some(problem) = form.label_problem() {
            ui.label(RichText::new(problem).color(p.error));
        }

        if form.show_advanced() {
            ui.add_space(6.0);
            ui.collapsing("Advanced", |ui| {
                ui.checkbox(
                    &mut form.compat_original_style,
                    "Format the Xbox 1 Compatibility partition in the original Xbox (little endian) style",
                );
            });
        }

        let phrase = form.confirmation_phrase();
        confirm_line(ui, p, &phrase, &mut form.confirm);

        ui.add_space(14.0);
        button_row(ui, |ui| {
            if danger_button(ui, p, "Format", form.can_format()) {
                outcome = Outcome::Accept;
            }
            if ui.add(Button::new("Cancel").min_size(egui::vec2(80.0, 0.0))).clicked() {
                outcome = Outcome::Cancel;
            }
        });
    });
    if matches!(outcome, Outcome::Open) && escape(ctx) {
        outcome = Outcome::Cancel;
    }
    outcome
}

fn backup_window(ctx: &egui::Context, p: &Palette, form: &mut BackupForm) -> Outcome {
    form.refresh();
    let mut outcome = Outcome::Open;
    dialog(ctx, p, 520.0, |ui| {
        heading(ui, &form.heading());
        ui.add_space(6.0);
        muted(
            ui,
            p,
            "Saves an exact copy of the whole drive in one file, every partition included. Later you can load it to look inside, or restore it onto another drive. It can take a while, and you can stop at any time.",
        );
        ui.add_space(12.0);

        ui.label("Save it as");
        ui.horizontal(|ui| {
            if ui.button("Browse...").clicked() {
                let current = std::path::Path::new(&form.path);
                let mut dialog = rfd::FileDialog::new().set_title("Save the backup as");
                if let Some(folder) = current.parent().filter(|f| f.is_dir()) {
                    dialog = dialog.set_directory(folder);
                }
                if let Some(name) = current.file_name() {
                    dialog = dialog.set_file_name(name.to_string_lossy());
                }
                if let Some(chosen) = dialog.save_file() {
                    form.path = chosen.to_string_lossy().into_owned();
                }
            }
            ui.add(TextEdit::singleline(&mut form.path).desired_width(f32::INFINITY));
        });
        if let Some(problem) = form.problem() {
            ui.label(RichText::new(problem).color(p.error));
        }
        if let Some(warning) = form.warning() {
            ui.label(RichText::new(warning).color(p.note));
        }
        muted(ui, p, &format!("{} {}", form.size_text(), form.space_text()));

        ui.add_space(12.0);
        ui.checkbox(
            &mut form.verify,
            "Read the backup back afterwards and check it matches (takes a little longer)",
        );
        ui.add_space(6.0);
        ui.checkbox(
            &mut form.tolerate_read_errors,
            "Keep going past parts of the drive that can't be read",
        );
        under_checkbox(
            ui,
            p,
            "For an old or failing drive. What can't be read is saved as zeros and listed in a report beside the backup, and the backup is marked incomplete, so Restore asks you to confirm before using it. It gives up if a long stretch in a row can't be read, which usually means the cable came out. A failing drive can be very slow here, and you can stop at any time.",
        );

        ui.add_space(14.0);
        button_row(ui, |ui| {
            if accent_button(ui, p, "Create backup", form.can_create()) {
                outcome = Outcome::Accept;
            }
            if ui.add(Button::new("Cancel").min_size(egui::vec2(80.0, 0.0))).clicked() {
                outcome = Outcome::Cancel;
            }
        });
    });
    if matches!(outcome, Outcome::Open) && escape(ctx) {
        outcome = Outcome::Cancel;
    }
    outcome
}

fn restore_window(ctx: &egui::Context, p: &Palette, form: &mut RestoreForm) -> Outcome {
    form.refresh();
    let mut outcome = Outcome::Open;
    dialog(ctx, p, 580.0, |ui| {
        heading(ui, "Restore a backup to a drive");
        ui.add_space(10.0);
        boxed(ui, p.danger_background, p.danger_border, &form.warning());
        ui.add_space(12.0);

        ui.label("Backup file");
        ui.horizontal(|ui| {
            if ui.button("Browse...").clicked()
                && let Some(chosen) = rfd::FileDialog::new()
                    .set_title("Pick the backup")
                    .add_filter("Drive backups", &["img", "bin", "iso"])
                    .add_filter("All files", &["*"])
                    .pick_file()
            {
                form.backup_path = chosen.to_string_lossy().into_owned();
                form.refresh();
            }
            ui.add(TextEdit::singleline(&mut form.backup_path).desired_width(f32::INFINITY));
        });
        form.refresh();
        if let Some(problem) = form.backup_problem() {
            ui.label(RichText::new(problem).color(p.error));
        }
        muted(ui, p, &form.backup_note());

        ui.add_space(10.0);
        ui.label("Restore it to");
        let mut pick = None;
        Frame::new()
            .fill(p.card)
            .stroke(Stroke::new(1.0, p.border))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::same(6))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                    for (i, target) in form.targets.iter().enumerate() {
                        let selected = form.selected == Some(i);
                        ui.add_enabled_ui(target.enabled(), |ui| {
                            let response = ui.selectable_label(selected, RichText::new(target.disk.display()).strong());
                            if response.clicked() {
                                pick = Some(i);
                            }
                            if let Some(note) = &target.problem {
                                ui.label(RichText::new(note).color(p.note).size(12.0));
                            }
                        });
                    }
                });
            });
        if let Some(i) = pick {
            form.select(Some(i));
        }

        if form.backup_incomplete() {
            ui.add_space(8.0);
            ui.add(
                egui::Label::new(
                    RichText::new(
                        "This backup is incomplete. Parts of the old drive couldn't be read and were saved as zeros, so the drive it makes will be missing that data, and a console may refuse it or lose some games or saves. The report beside the backup lists where.",
                    )
                    .color(p.error),
                )
                .wrap(),
            );
            ui.checkbox(
                &mut form.allow_incomplete,
                "Restore it anyway, I accept that parts of it are missing",
            );
        }

        ui.add_space(10.0);
        ui.checkbox(
            &mut form.verify,
            "Read the drive back afterwards and check it matches the backup (takes about as long again)",
        );
        let can_keep = form.can_keep_header();
        let mut keep = form.keep_header();
        ui.add_enabled_ui(can_keep, |ui| {
            if ui
                .checkbox(&mut keep, "Keep this drive's own security sector (its first 512 KB)")
                .changed()
            {
                form.set_keep_header(keep);
            }
        });
        ui.horizontal(|ui| {
            ui.add_space(22.0);
            ui.add(egui::Label::new(RichText::new(form.keep_header_note()).color(p.muted).size(12.0)).wrap());
        });

        let phrase = form.confirmation_phrase();
        confirm_line(ui, p, &phrase, &mut form.confirm);

        ui.add_space(14.0);
        button_row(ui, |ui| {
            if danger_button(ui, p, "Restore", form.can_restore()) {
                outcome = Outcome::Accept;
            }
            if ui.add(Button::new("Cancel").min_size(egui::vec2(80.0, 0.0))).clicked() {
                outcome = Outcome::Cancel;
            }
        });
    });
    if matches!(outcome, Outcome::Open) && escape(ctx) {
        outcome = Outcome::Cancel;
    }
    outcome
}

/// A line of small print under a checkbox, lined up with its text.
fn under_checkbox(ui: &mut egui::Ui, p: &Palette, text: &str) {
    ui.horizontal(|ui| {
        ui.add_space(22.0);
        ui.add(egui::Label::new(RichText::new(text).color(p.muted).size(12.0)).wrap());
    });
}

fn mount_options_window(ctx: &egui::Context, p: &Palette, choices: &mut MountChoices) -> Outcome {
    let mut outcome = Outcome::Open;
    dialog(ctx, p, 600.0, |ui| {
        heading(ui, "Mount options");
        ui.add_space(6.0);
        muted(
            ui,
            p,
            "These count the next time you press Mount. Check and Label look through the changes file too, while try-out mode is on.",
        );
        ui.add_space(10.0);

        // the window can be taller than the program's, so the options scroll and the buttons stay
        let room = (ctx.content_rect().height() - 190.0).max(160.0);
        egui::ScrollArea::vertical()
            .max_height(room)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                if !cfg!(windows) {
                    mount_folder_section(ui, p, choices);
                    ui.add_space(14.0);
                }

                ui.checkbox(
                    &mut choices.try_out,
                    "Try-out mode: keep the changes in a separate file and leave the drive alone",
                );
                under_checkbox(
                    ui,
                    p,
                    "With Allow writing ticked, everything changed in the file manager goes into this file, and the drive itself is only ever read. Mount again with the same file to see the changes. Later, the Try-out changes button next to Mount options looks through them, applies them to the drive (after a verified backup) or throws them away.",
                );
                ui.add_enabled_ui(choices.try_out, |ui| {
                    ui.horizontal(|ui| {
                        if ui.button("Browse...").clicked() {
                            let current = std::path::Path::new(choices.changes_file.trim());
                            let mut dialog = rfd::FileDialog::new()
                                .set_title("Where to keep the changes")
                                .add_filter("Changes files", &["fxdiff"])
                                .add_filter("All files", &["*"]);
                            if let Some(folder) = current.parent().filter(|f| f.is_dir()) {
                                dialog = dialog.set_directory(folder);
                            }
                            dialog = dialog.set_file_name(
                                current
                                    .file_name()
                                    .map(|n| n.to_string_lossy().into_owned())
                                    .unwrap_or_else(|| "try-out.fxdiff".into()),
                            );
                            if let Some(chosen) = dialog.save_file() {
                                choices.changes_file = chosen.to_string_lossy().into_owned();
                            }
                        }
                        ui.add(
                            TextEdit::singleline(&mut choices.changes_file)
                                .hint_text("Where to keep the changes")
                                .desired_width(f32::INFINITY),
                        );
                    });
                    under_checkbox(
                        ui,
                        p,
                        "A file that already exists is used again, with its changes in it. It only fits the drive it was made for.",
                    );
                });

                ui.add_space(14.0);
                ui.checkbox(&mut choices.cut_names, "Shorten names longer than 42 characters");
                under_checkbox(
                    ui,
                    p,
                    "FATX names can't be longer. Without this, a name that long is refused. With it, the name becomes its start, a ~ and a short code, so two long names that begin the same stay two names. The long name keeps working while this is ticked.",
                );

                if !cfg!(windows) {
                    ui.add_space(14.0);
                    ui.label("Who the files belong to");
                    ui.horizontal(|ui| {
                        ui.label("Owner");
                        ui.add(TextEdit::singleline(&mut choices.owner).hint_text("you").desired_width(70.0));
                        ui.label("Group");
                        ui.add(TextEdit::singleline(&mut choices.group).hint_text("yours").desired_width(70.0));
                        ui.label("Mask");
                        ui.add(TextEdit::singleline(&mut choices.mask).hint_text("022").desired_width(60.0));
                    });
                    muted(
                        ui,
                        p,
                        "Owner and group are numbers (id -u and id -g print yours). The mask is octal, like a umask: the permission bits nobody gets. Leave them empty for the usual, the user running the program with folders 755 and files 644. Started with sudo, the owner and group start as the person who ran sudo.",
                    );
                }
            });

        let problem = choices.problem();
        if let Some(problem) = &problem {
            ui.add_space(8.0);
            ui.add(egui::Label::new(RichText::new(problem).color(p.error)).wrap());
        }

        ui.add_space(14.0);
        button_row(ui, |ui| {
            if accent_button(ui, p, "OK", problem.is_none()) {
                outcome = Outcome::Accept;
            }
            if ui.add(Button::new("Cancel").min_size(egui::vec2(80.0, 0.0))).clicked() {
                outcome = Outcome::Cancel;
            }
        });
    });
    if matches!(outcome, Outcome::Open) && escape(ctx) {
        outcome = Outcome::Cancel;
    }
    outcome
}

/// Where to mount it: a folder typed or picked, with what is found out about it said right under.
fn mount_folder_section(ui: &mut egui::Ui, p: &Palette, choices: &mut MountChoices) {
    ui.label("Where to mount it");
    // a closed /dev/fuse stops every mount whatever the folder, so it comes first
    if let Some(problem) = fx_mount::fuse_access_problem() {
        ui.add(egui::Label::new(RichText::new(problem).color(p.error).size(12.5)).wrap());
        ui.add_space(4.0);
    }
    ui.horizontal(|ui| {
        if ui.button("Browse...").clicked() {
            let current = choices.mount_folder().map(std::path::PathBuf::from);
            let mut dialog = rfd::FileDialog::new().set_title("Folder to mount the drive on");
            // start in the folder itself, or in the closest one above it that exists
            let start = current
                .as_deref()
                .and_then(|c| c.ancestors().find(|a| a.is_dir()))
                .map(std::path::Path::to_path_buf)
                .or_else(|| Some(std::path::PathBuf::from("/mnt")).filter(|m| m.is_dir()));
            if let Some(start) = start {
                dialog = dialog.set_directory(start);
            }
            if let Some(chosen) = dialog.pick_folder() {
                choices.mount_point = chosen.to_string_lossy().into_owned();
            }
        }
        ui.add(
            TextEdit::singleline(&mut choices.mount_point)
                .hint_text("Usual place: freeXplorer-rs in your home folder")
                .desired_width(f32::INFINITY),
        );
    });
    match choices.mount_point_check() {
        None => {
            under_checkbox(
                ui,
                p,
                "Leave it empty to mount in a folder named after the partition, inside freeXplorer-rs in your home folder. Or give one, such as /mnt/xbox: the program says here whether it can be used.",
            );
        }
        Some(check) => {
            ui.horizontal(|ui| {
                ui.add_space(22.0);
                ui.vertical(|ui| match &check.problem {
                    Some(problem) => {
                        ui.add(egui::Label::new(RichText::new(problem).color(p.error).size(12.5)).wrap());
                    }
                    None => {
                        ui.add(
                            egui::Label::new(
                                RichText::new(format!("This drive can be mounted on {}.", check.folder.display()))
                                    .color(p.good)
                                    .size(12.5),
                            )
                            .wrap(),
                        );
                        for note in &check.notes {
                            ui.add(egui::Label::new(RichText::new(note).color(p.note).size(12.0)).wrap());
                        }
                    }
                });
            });
        }
    }
}

/// What can be done with the changes kept in try-out mode, in steps: what to do, then the questions
/// for applying them, or the last look before throwing them away.
fn changes_window(ctx: &egui::Context, p: &Palette, form: &mut ChangesForm) -> ChangesAction {
    form.refresh();
    let mut action = ChangesAction::Stay;
    let wrapped = |ui: &mut egui::Ui, text: String| {
        ui.add(egui::Label::new(text).wrap());
    };
    dialog(ctx, p, 580.0, |ui| match form.step {
        ChangesStep::Overview => {
            heading(ui, "Try-out changes");
            ui.add_space(6.0);
            wrapped(
                ui,
                format!(
                    "Every change made in try-out mode is kept in {} ({}). {} itself hasn't been written to.",
                    form.file_name(),
                    fx_core::size::format(form.file_bytes),
                    form.target_text()
                ),
            );
            muted(ui, p, &form.file.display().to_string());
            ui.add_space(12.0);

            for (label, what, step) in [
                (
                    "Review changes",
                    "List the files and folders that were added, changed or removed, compared with the drive. Nothing is changed.",
                    0,
                ),
                (
                    "Apply to the drive...",
                    "Make a backup of the whole drive and check it, write the changes to the drive and check it again.",
                    1,
                ),
                (
                    "Discard changes...",
                    "Delete the changes file. The drive isn't touched, you just lose the changes.",
                    2,
                ),
            ] {
                ui.horizontal(|ui| {
                    if ui.add(Button::new(label).min_size(egui::vec2(160.0, 0.0))).clicked() {
                        match step {
                            0 => action = ChangesAction::Review,
                            1 => form.step = ChangesStep::Apply,
                            _ => form.step = ChangesStep::Discard,
                        }
                    }
                    ui.add(egui::Label::new(RichText::new(what).color(p.muted).size(12.0)).wrap());
                });
                ui.add_space(4.0);
            }
            ui.add_space(10.0);
            button_row(ui, |ui| {
                if ui.add(Button::new("Close").min_size(egui::vec2(80.0, 0.0))).clicked() {
                    action = ChangesAction::Close;
                }
            });
        }
        ChangesStep::Apply => {
            heading(ui, &format!("Apply the changes to {}", form.target_text()));
            ui.add_space(6.0);
            wrapped(
                ui,
                format!(
                    "This writes the changes kept in {} to {} itself. First a backup of all of it is made at the place below and read back to check it. Then the changes are written and the drive is checked again. The changes file is kept afterwards.",
                    form.file_name(),
                    form.target_text()
                ),
            );
            ui.add_space(4.0);
            ui.add(
                egui::Label::new(
                    RichText::new(
                        "If anything goes wrong while writing, Restore that backup. Keep it on a different physical drive than the one being changed: the program can't tell if it is.",
                    )
                    .color(p.muted)
                    .size(12.0),
                )
                .wrap(),
            );
            ui.add_space(10.0);

            ui.label("Save the backup as");
            ui.horizontal(|ui| {
                if ui.button("Browse...").clicked() {
                    let current = std::path::Path::new(&form.backup);
                    let mut dialog = rfd::FileDialog::new().set_title("Save the backup as");
                    if let Some(folder) = current.parent().filter(|f| f.is_dir()) {
                        dialog = dialog.set_directory(folder);
                    }
                    if let Some(name) = current.file_name() {
                        dialog = dialog.set_file_name(name.to_string_lossy());
                    }
                    if let Some(chosen) = dialog.save_file() {
                        form.backup = chosen.to_string_lossy().into_owned();
                    }
                }
                ui.add(TextEdit::singleline(&mut form.backup).desired_width(f32::INFINITY));
            });
            if let Some(problem) = form.backup_problem() {
                ui.label(RichText::new(problem).color(p.error));
            }
            if let Some(warning) = form.backup_warning() {
                ui.label(RichText::new(warning).color(p.note));
            }
            muted(ui, p, &form.backup_space_text());

            match &form.disk {
                Some(_) => {
                    let phrase = form.confirmation_phrase();
                    confirm_line(ui, p, &phrase, &mut form.typed);
                }
                None => {
                    ui.add_space(10.0);
                    let text = format!("I understand that {} will be changed.", form.title);
                    ui.checkbox(&mut form.understood, text);
                }
            }

            ui.add_space(14.0);
            button_row(ui, |ui| {
                if danger_button(ui, p, "Apply the changes", form.can_apply()) {
                    action = ChangesAction::Apply;
                }
                if ui.add(Button::new("Back").min_size(egui::vec2(80.0, 0.0))).clicked() {
                    form.step = ChangesStep::Overview;
                }
            });
        }
        ChangesStep::Discard => {
            heading(ui, "Discard the changes?");
            ui.add_space(6.0);
            wrapped(
                ui,
                format!(
                    "{} and every change in it ({}) will be deleted. {} itself isn't touched. This can't be undone.",
                    form.file_name(),
                    fx_core::size::format(form.file_bytes),
                    form.target_text()
                ),
            );
            ui.add_space(14.0);
            button_row(ui, |ui| {
                if danger_button(ui, p, "Delete the changes file", true) {
                    action = ChangesAction::Discard;
                }
                if ui.add(Button::new("Back").min_size(egui::vec2(80.0, 0.0))).clicked() {
                    form.step = ChangesStep::Overview;
                }
            });
        }
    });
    if matches!(action, ChangesAction::Stay) && escape(ctx) {
        match form.step {
            ChangesStep::Overview => action = ChangesAction::Close,
            _ => form.step = ChangesStep::Overview,
        }
    }
    action
}

fn label_window(ctx: &egui::Context, p: &Palette, form: &mut LabelForm) -> Outcome {
    let mut outcome = Outcome::Open;
    dialog(ctx, p, 500.0, |ui| {
        heading(ui, &form.heading());
        ui.add_space(6.0);
        muted(
            ui,
            p,
            "The name the console and the file manager show for this partition. 15 characters at most. Leave it empty to remove the label.",
        );
        ui.add_space(12.0);
        ui.add(
            TextEdit::singleline(&mut form.text)
                .hint_text("No label")
                .desired_width(f32::INFINITY),
        );
        if let Some(problem) = form.problem() {
            ui.label(RichText::new(problem).color(p.error));
        }
        ui.add_space(10.0);
        let color = if form.info.changes_file.is_some() {
            p.muted
        } else {
            p.note
        };
        ui.add(egui::Label::new(RichText::new(form.effect()).color(color).size(12.0)).wrap());

        ui.add_space(14.0);
        button_row(ui, |ui| {
            if accent_button(ui, p, "Save label", form.can_save()) {
                outcome = Outcome::Accept;
            }
            if ui.add(Button::new("Cancel").min_size(egui::vec2(80.0, 0.0))).clicked() {
                outcome = Outcome::Cancel;
            }
        });
    });
    if matches!(outcome, Outcome::Open) && escape(ctx) {
        outcome = Outcome::Cancel;
    }
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{PartRow, SourceRow};
    use crate::theme;
    use fx_core::device::MemoryDevice;
    use fx_core::xbox360::scanner;
    use fx_platform::DiskInfo;

    fn form_for_a_drive() -> ChangesForm {
        let device: fx_core::Device = std::sync::Arc::new(MemoryDevice::new(6 << 30));
        fx_core::xbox360::formatter::format(
            &device,
            &["sysext", "sysext2", "compat", "content"],
            &Default::default(),
            |_, _| {},
        )
        .unwrap();
        let scan = scanner::scan(device.as_ref()).unwrap();
        let part = PartRow {
            detected: scan.partitions.iter().find(|p| p.id() == "content").unwrap().clone(),
            format: String::new(),
            mount: None,
        };
        let disk = DiskInfo {
            id: "3".into(),
            path: String::new(),
            length: 6 << 30,
            sector_size: 512,
            physical_sector_size: 0,
            model: "Test".into(),
            serial: String::new(),
            bus: "USB".into(),
            removable: true,
            has_volumes: false,
            is_system: false,
        };
        let source = SourceRow::from_disk(&disk);
        ChangesForm::new(
            &source,
            &part,
            std::env::temp_dir().join("try.fxdiff"),
            &std::env::temp_dir(),
        )
    }

    /// Nobody is looking at the window here, but drawing every step for a few frames finds the
    /// mistakes that only show up when it's laid out (a panic, a window that doesn't settle).
    #[test]
    fn the_changes_window_draws_every_step_and_waits_for_a_click() {
        let ctx = egui::Context::default();
        let p = theme::palette(false);
        let mut form = form_for_a_drive();
        for step in [ChangesStep::Overview, ChangesStep::Apply, ChangesStep::Discard] {
            form.step = step;
            for _ in 0..3 {
                let mut action = None;
                ctx.run_ui(egui::RawInput::default(), |ui| {
                    action = Some(changes_window(&ui.ctx().clone(), &p, &mut form));
                })
                .drop_without_applying_deltas();
                assert!(matches!(action, Some(ChangesAction::Stay)));
            }
            assert_eq!(form.step, step, "nothing was clicked, so it stays where it was");
        }
    }

    #[test]
    fn the_backup_window_draws_with_the_new_tick() {
        let ctx = egui::Context::default();
        let p = theme::palette(true);
        let disk = form_for_a_drive().disk.unwrap();
        let mut form = BackupForm::new(disk, &std::env::temp_dir(), "x.img");
        assert!(
            !form.tolerate_read_errors,
            "keeping going past bad parts has to be asked for"
        );
        for _ in 0..3 {
            let mut outcome = None;
            ctx.run_ui(egui::RawInput::default(), |ui| {
                outcome = Some(backup_window(&ui.ctx().clone(), &p, &mut form));
            })
            .drop_without_applying_deltas();
            assert!(matches!(outcome, Some(Outcome::Open)));
        }
    }
}
