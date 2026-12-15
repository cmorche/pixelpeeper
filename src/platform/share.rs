use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShareMode {
    /// Pass the file path directly (e.g. Telegram `-sendpath`, KDE Connect, GIMP, Krita).
    DirectFile,
    /// Copy image to clipboard AND launch/focus the app so one Ctrl+V sends it (Signal, Discord, Slack).
    CopyAndFocus,
}

#[derive(Debug, Clone)]
pub struct ShareTarget {
    pub name: String,
    pub desktop_id: String,
    pub desktop_path: PathBuf,
    pub mode: ShareMode,
    #[allow(dead_code)]
    pub exec_hint: String,
}

struct KnownApp {
    name: &'static str,
    desktop_ids: &'static [&'static str],
    mode: ShareMode,
    exec_hint: &'static str,
}

/// Curated priority list of popular messaging, device-transfer, and image apps.
const KNOWN_APPS: &[KnownApp] = &[
    KnownApp {
        name: "Signal",
        desktop_ids: &["org.signal.Signal.desktop", "signal-desktop.desktop"],
        mode: ShareMode::CopyAndFocus,
        exec_hint: "signal",
    },
    KnownApp {
        name: "Telegram",
        desktop_ids: &[
            "org.telegram.desktop.desktop",
            "telegramdesktop.desktop",
            "telegram-desktop.desktop",
        ],
        mode: ShareMode::DirectFile,
        exec_hint: "telegram",
    },
    KnownApp {
        name: "Discord",
        desktop_ids: &["com.discordapp.Discord.desktop", "discord.desktop"],
        mode: ShareMode::CopyAndFocus,
        exec_hint: "discord",
    },
    KnownApp {
        name: "Vesktop",
        desktop_ids: &["dev.vencord.Vesktop.desktop", "vesktop.desktop"],
        mode: ShareMode::CopyAndFocus,
        exec_hint: "vesktop",
    },
    KnownApp {
        name: "LocalSend",
        desktop_ids: &[
            "org.localsend.localsend_app.desktop",
            "localsend_app.desktop",
            "localsend.desktop",
        ],
        mode: ShareMode::DirectFile,
        exec_hint: "localsend",
    },
    KnownApp {
        name: "KDE Connect",
        desktop_ids: &[
            "org.kde.kdeconnect.handler.desktop",
            "org.kde.kdeconnect.app.desktop",
        ],
        mode: ShareMode::DirectFile,
        exec_hint: "kdeconnect",
    },
    KnownApp {
        name: "Slack",
        desktop_ids: &["com.slack.Slack.desktop", "slack.desktop"],
        mode: ShareMode::CopyAndFocus,
        exec_hint: "slack",
    },
    KnownApp {
        name: "Element",
        desktop_ids: &["im.riot.Riot.desktop", "element-desktop.desktop"],
        mode: ShareMode::CopyAndFocus,
        exec_hint: "element",
    },
    KnownApp {
        name: "WhatsApp",
        desktop_ids: &[
            "io.github.mimbrero.WhatsAppDesktop.desktop",
            "com.rtosta.zapzap.desktop",
            "whatsapp-for-linux.desktop",
        ],
        mode: ShareMode::CopyAndFocus,
        exec_hint: "whatsapp",
    },
    KnownApp {
        name: "Beeper",
        desktop_ids: &["com.beeper.Beeper.desktop", "beeper.desktop"],
        mode: ShareMode::CopyAndFocus,
        exec_hint: "beeper",
    },
    KnownApp {
        name: "Thunderbird",
        desktop_ids: &["org.mozilla.Thunderbird.desktop", "mozilla-thunderbird.desktop", "thunderbird.desktop"],
        mode: ShareMode::DirectFile,
        exec_hint: "thunderbird",
    },
    KnownApp {
        name: "GIMP",
        desktop_ids: &["org.gimp.GIMP.desktop", "gimp.desktop"],
        mode: ShareMode::DirectFile,
        exec_hint: "gimp",
    },
    KnownApp {
        name: "Krita",
        desktop_ids: &["org.kde.krita.desktop", "krita.desktop"],
        mode: ShareMode::DirectFile,
        exec_hint: "krita",
    },
    KnownApp {
        name: "Inkscape",
        desktop_ids: &["org.inkscape.Inkscape.desktop", "inkscape.desktop"],
        mode: ShareMode::DirectFile,
        exec_hint: "inkscape",
    },
    KnownApp {
        name: "Firefox",
        desktop_ids: &["org.mozilla.firefox.desktop", "firefox.desktop"],
        mode: ShareMode::DirectFile,
        exec_hint: "firefox",
    },
    KnownApp {
        name: "Brave",
        desktop_ids: &["com.brave.Browser.desktop", "brave-browser.desktop"],
        mode: ShareMode::DirectFile,
        exec_hint: "brave",
    },
    KnownApp {
        name: "Chrome",
        desktop_ids: &["com.google.Chrome.desktop", "google-chrome.desktop"],
        mode: ShareMode::DirectFile,
        exec_hint: "chrome",
    },
];

/// Discovers installed shareable applications on the current OS,
/// excluding any app names in `hidden_apps`.
pub fn discover_share_targets(hidden_apps: &[String]) -> Vec<ShareTarget> {
    #[cfg(target_os = "linux")]
    {
        let mut search_dirs: Vec<PathBuf> = vec![
            PathBuf::from("/usr/share/applications"),
            PathBuf::from("/usr/local/share/applications"),
            PathBuf::from("/var/lib/flatpak/exports/share/applications"),
        ];
        if let Some(data) = dirs::data_local_dir() {
            search_dirs.push(data.join("applications"));
            search_dirs.push(data.join("flatpak/exports/share/applications"));
        }

        let mut found = Vec::new();
        for app in KNOWN_APPS {
            if hidden_apps.iter().any(|h| h.eq_ignore_ascii_case(app.name)) {
                continue;
            }
            'id_loop: for &desktop_id in app.desktop_ids {
                for dir in &search_dirs {
                    let full_path = dir.join(desktop_id);
                    if full_path.exists() {
                        found.push(ShareTarget {
                            name: app.name.to_string(),
                            desktop_id: desktop_id.to_string(),
                            desktop_path: full_path,
                            mode: app.mode,
                            exec_hint: app.exec_hint.to_string(),
                        });
                        break 'id_loop;
                    }
                }
            }
        }
        found
    }

    #[cfg(target_os = "windows")]
    {
        let mut found = Vec::new();
        let local = dirs::data_local_dir().unwrap_or_default();
        let roaming = dirs::config_dir().unwrap_or_default();

        let candidates: &[(&str, PathBuf, ShareMode, &str)] = &[
            (
                "Signal",
                local.join("Programs/signal-desktop/Signal.exe"),
                ShareMode::CopyAndFocus,
                "signal",
            ),
            (
                "Telegram",
                roaming.join("Telegram Desktop/Telegram.exe"),
                ShareMode::DirectFile,
                "telegram",
            ),
            (
                "LocalSend",
                PathBuf::from(r"C:\Program Files\LocalSend\localsend_app.exe"),
                ShareMode::DirectFile,
                "localsend",
            ),
            (
                "Discord",
                local.join("Discord/Update.exe"),
                ShareMode::CopyAndFocus,
                "discord",
            ),
            (
                "Slack",
                local.join("slack/slack.exe"),
                ShareMode::CopyAndFocus,
                "slack",
            ),
        ];

        for (name, exe, mode, hint) in candidates {
            if hidden_apps.iter().any(|h| h.eq_ignore_ascii_case(name)) {
                continue;
            }
            if exe.exists() {
                found.push(ShareTarget {
                    name: (*name).to_string(),
                    desktop_id: exe.to_string_lossy().to_string(),
                    desktop_path: exe.clone(),
                    mode: *mode,
                    exec_hint: (*hint).to_string(),
                });
            }
        }
        found
    }

    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    {
        let _ = hidden_apps;
        Vec::new()
    }
}

/// Launches the chosen share target with `image_path`.
/// For `CopyAndFocus` apps (Signal, Discord, Slack, etc.), the caller should copy the image
/// to the clipboard before calling this so one `Ctrl+V` sends it immediately.
pub fn launch_share_target(target: ShareTarget, image_path: PathBuf) {
    thread::spawn(move || {
        #[cfg(target_os = "linux")]
        {
            launch_linux(&target, &image_path);
        }

        #[cfg(target_os = "windows")]
        {
            launch_windows(&target, &image_path);
        }
    });
}

#[cfg(target_os = "linux")]
fn launch_linux(target: &ShareTarget, image_path: &Path) {
    // 1. Special-case apps with dedicated send-file flags
    if target.exec_hint == "telegram" {
        if Command::new("telegram-desktop")
            .arg("-sendpath")
            .arg(image_path)
            .spawn()
            .is_ok()
        {
            return;
        }
        if Command::new("flatpak")
            .args(["run", "org.telegram.desktop", "-sendpath"])
            .arg(image_path)
            .spawn()
            .is_ok()
        {
            return;
        }
    }

    if target.exec_hint == "kdeconnect" {
        if Command::new("kdeconnect-handler")
            .arg(image_path)
            .spawn()
            .is_ok()
        {
            return;
        }
    }

    if target.exec_hint == "thunderbird" {
        let uri = crate::platform::path_to_file_uri(image_path);
        if Command::new("thunderbird")
            .args(["-compose", &format!("attachment='{uri}'")])
            .spawn()
            .is_ok()
        {
            return;
        }
    }

    // 2. If it's a Flatpak exported .desktop file, launch directly with `flatpak run <app_id>`
    let path_str = target.desktop_path.to_string_lossy();
    if path_str.contains("/flatpak/exports/share/applications/") {
        let app_id = target
            .desktop_id
            .strip_suffix(".desktop")
            .unwrap_or(&target.desktop_id);
        let mut cmd = Command::new("flatpak");
        cmd.arg("run").arg(app_id);
        if target.mode == ShareMode::DirectFile {
            cmd.arg(image_path);
        }
        if cmd.spawn().is_ok() {
            return;
        }
    }

    // 3. Standard `gio launch <full_desktop_path> [file]` (reliable on Fedora & KDE Plasma)
    let mut gio = Command::new("gio");
    gio.arg("launch").arg(&target.desktop_path);
    if target.mode == ShareMode::DirectFile {
        gio.arg(image_path);
    }
    if let Ok(status) = gio.status() {
        if status.success() {
            return;
        }
    }

    // 4. Fallback to KDE `kioclient exec <full_desktop_path>`
    let mut kio = Command::new("kioclient");
    kio.arg("exec");
    if target.mode == ShareMode::DirectFile {
        kio.arg(image_path);
    } else {
        kio.arg(&target.desktop_path);
    }
    let _ = kio.spawn();
}

#[cfg(target_os = "windows")]
fn launch_windows(target: &ShareTarget, image_path: &Path) {
    let mut cmd = Command::new(&target.desktop_id);
    if target.exec_hint == "telegram" {
        cmd.arg("-sendpath").arg(image_path);
    } else if target.exec_hint == "discord" {
        cmd.args(["--processStart", "Discord.exe"]);
    } else if target.mode == ShareMode::DirectFile {
        cmd.arg(image_path);
    }
    let _ = cmd.spawn();
}
