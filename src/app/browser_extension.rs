//! Settings: setting up the browser extension that downloads the video on the page being
//! watched (`extension/`, `crate::browser`). One button connects the app to Chrome, Edge and
//! Firefox for this Windows user; the steps below it are what the person does in the browser.
use super::{
    App,
    theme::{SPACE_L, SPACE_XS, SUCCESS, caption, card, primary, section_title, semibold},
};
use crate::session::chrome::{self, registry};
use eframe::egui;

/// What one browser needs: its name, the page to open, and its steps after that page.
const BROWSERS: [(&str, &str, &[&str]); 3] = [
    (
        "Chrome",
        "chrome://extensions",
        &[
            "Turn on “Developer mode” at the top right of that page.",
            "Click “Load unpacked”. In the window that opens, paste the folder below into the Folder box and click “Select Folder”.",
            "Click the puzzle icon next to the address bar, then the pin beside stream-dlp.",
        ],
    ),
    (
        "Edge",
        "edge://extensions",
        &[
            "Turn on “Developer mode” on the left of that page.",
            "Click “Load unpacked”. In the window that opens, paste the folder below into the Folder box and click “Select Folder”.",
            "Click the puzzle icon next to the address bar, then the eye beside stream-dlp.",
        ],
    ),
    (
        "Firefox",
        "about:debugging#/runtime/this-firefox",
        &[
            "Click “Load Temporary Add-on…”. In the window that opens, paste the folder below into the address bar at the top, press Enter and open the file “manifest”.",
            "Firefox removes the button every time it closes, so repeat this after starting Firefox.",
        ],
    ),
];

fn copy_row(ui: &mut egui::Ui, text: &str) {
    ui.horizontal_wrapped(|ui| {
        ui.label(semibold(text));
        if ui.small_button("Copy").clicked() {
            ui.ctx().copy_text(text.to_owned());
        }
    });
}

impl App {
    fn browser_connected(&mut self) -> bool {
        *self.browser_setup.get_or_insert_with(|| {
            match (chrome::folder(), std::env::current_exe()) {
                (Some(folder), Ok(exe)) => {
                    registry::registered_for(&registry::UserRegistry, &folder, &exe)
                }
                _ => false,
            }
        })
    }

    fn connect_browsers(&mut self) {
        let result = chrome::folder()
            .ok_or_else(|| "The app data folder is unknown.".to_owned())
            .and_then(|folder| {
                let exe = std::env::current_exe()
                    .map_err(|_| "The app's location is unknown, so it cannot be connected.")?;
                registry::register(&mut registry::UserRegistry, &folder, &exe)
            });
        self.browser_setup_error = result.err();
        self.browser_setup = None;
    }

    fn disconnect_browsers(&mut self) {
        if self.extension.stop() {
            self.remove_extension_session();
        }
        self.browser_setup_error = chrome::folder()
            .ok_or_else(|| "The app data folder is unknown.".to_owned())
            .and_then(|folder| registry::unregister(&mut registry::UserRegistry, &folder))
            .err();
        self.browser_setup = None;
    }

    pub(super) fn browser_extension_settings(&mut self, ui: &mut egui::Ui) {
        if !cfg!(windows) {
            return;
        }
        ui.add_space(SPACE_L);
        card(ui, |ui| {
            section_title(ui, "Download from your browser");
            ui.label("Add a stream-dlp button to Chrome, Edge or Firefox. When you watch a video, click the button and the video is saved to your Downloads folder. You do not need to open this app.");
            let Some(folder) = chrome::extension_folder() else {
                ui.label(caption("The browser button's files are missing from this copy of stream-dlp. Install stream-dlp again to get them."));
                return;
            };
            if let Some(error) = &self.browser_setup_error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            if !self.browser_connected() {
                if primary(ui, "Set up the browser button", true).clicked() {
                    self.connect_browsers();
                }
                ui.label(caption("This lets your browsers start stream-dlp for a download. Nothing is installed in a browser until you follow the steps that appear here."));
                return;
            }
            ui.colored_label(
                SUCCESS,
                "Step 1 is done: stream-dlp is ready for your browsers.",
            );
            ui.add_space(SPACE_XS);
            ui.label(semibold(
                "Step 2: add the button, once, in the browser you use",
            ));
            let folder = folder.display().to_string();
            for (name, page, steps) in BROWSERS {
                egui::CollapsingHeader::new(name)
                    .id_salt(("browser-steps", name))
                    .show(ui, |ui| {
                        ui.label(format!("1. Open {name}. Copy this address, paste it into the address bar at the top and press Enter:"));
                        copy_row(ui, page);
                        for (number, step) in steps.iter().enumerate() {
                            ui.label(format!("{}. {step}", number + 2));
                            if number == usize::from(name != "Firefox") {
                                copy_row(ui, &folder);
                            }
                        }
                    });
            }
            ui.add_space(SPACE_XS);
            ui.label("Then open a video page and click the stream-dlp button.");
            ui.horizontal(|ui| {
                if ui.button("Open the folder").clicked() {
                    let _ = crate::platform::open_folder(std::path::Path::new(&folder));
                }
                if ui.button("Disconnect my browsers").clicked() {
                    self.disconnect_browsers();
                }
            });
            ui.label(caption("If you move or reinstall stream-dlp in another place, press Disconnect and set the button up again."));
        });
    }
}
