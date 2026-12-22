//! The small glass cards in the bottom-right corner of the main screen (the
//! support card, the update pop-up). Like Settings, each is its own process
//! showing one web page, so the web view and its memory are gone once the
//! card is closed.

use std::process::Child;
use std::sync::Mutex;

use tauri::{WebviewUrl, WebviewWindowBuilder};

use crate::bridge;

pub(crate) struct Card {
    /// `glowtune-lite.exe <flag> <port> <secret>` shows only this card.
    pub flag: &'static str,
    /// Also the window's label (see `capabilities/default.json`).
    label: &'static str,
    page: &'static str,
    title: &'static str,
    size: (f64, f64),
}

pub(crate) const SUPPORT: Card = Card {
    flag: "--support",
    label: "support",
    page: "support.html",
    title: "Support Glowtune",
    size: (400.0, 262.0),
};

pub(crate) const UPDATE: Card = Card {
    flag: "--update",
    label: "update",
    page: "update.html",
    title: "Glowtune Lite update",
    size: (400.0, 430.0),
};

const CARDS: [&Card; 2] = [&SUPPORT, &UPDATE];

const MARGIN: f64 = 18.0;

/// The open cards' processes, by flag.
static OPEN: Mutex<Vec<(&'static str, Child)>> = Mutex::new(Vec::new());

/// Shows the card, unless it is up already.
pub(crate) fn open(card: &Card, address: &bridge::Address) -> std::io::Result<()> {
    let Ok(mut open) = OPEN.lock() else {
        return Ok(());
    };
    open.retain_mut(|(_, child)| matches!(child.try_wait(), Ok(None)));
    if open.iter().any(|(flag, _)| *flag == card.flag) {
        return Ok(());
    }
    let child = std::process::Command::new(std::env::current_exe()?)
        .args([card.flag, &address.port.to_string(), &address.secret])
        .spawn()?;
    open.push((card.flag, child));
    Ok(())
}

pub(crate) fn close(card: &Card) {
    end(|flag| flag == card.flag);
}

/// Lite is quitting, or making way for its installer.
pub(crate) fn close_all() {
    end(|_| true);
}

fn end(which: impl Fn(&str) -> bool) {
    let Ok(mut open) = OPEN.lock() else {
        return;
    };
    open.retain_mut(|(flag, child)| {
        if !which(flag) {
            return true;
        }
        let _ = child.kill();
        let _ = child.wait();
        false
    });
}

/// The cards' process ids, so that clicking one doesn't count as leaving the
/// desktop.
pub(crate) fn pids() -> Vec<u32> {
    OPEN.lock()
        .map(|open| open.iter().map(|(_, child)| child.id()).collect())
        .unwrap_or_default()
}

/// The card a command line asks for.
pub(crate) fn asked(flag: &str) -> Option<&'static Card> {
    CARDS.into_iter().find(|card| card.flag == flag)
}

/// Runs a card's process: one small window; closing it ends the process.
pub(crate) fn run(card: &'static Card, port: u16, secret: String) {
    tauri::Builder::default()
        .manage(bridge::Address { port, secret })
        .invoke_handler(tauri::generate_handler![crate::lite])
        .setup(move |app| {
            let (width, height) = card.size;
            let window =
                WebviewWindowBuilder::new(app, card.label, WebviewUrl::App(card.page.into()))
                    .title(card.title)
                    .inner_size(width, height)
                    .resizable(false)
                    .maximizable(false)
                    .minimizable(false)
                    .decorations(false)
                    .transparent(true)
                    .shadow(true)
                    .skip_taskbar(true)
                    .always_on_top(true)
                    .focused(false)
                    .visible(false)
                    .effects(tauri::utils::config::WindowEffectsConfig {
                        effects: vec![tauri::window::Effect::Acrylic],
                        ..Default::default()
                    })
                    .build()?;
            if let Some(monitor) = app.primary_monitor()? {
                let scale = monitor.scale_factor();
                let area = monitor.work_area();
                let x = f64::from(area.position.x) + f64::from(area.size.width)
                    - (width + MARGIN) * scale;
                let y = f64::from(area.position.y) + f64::from(area.size.height)
                    - (height + MARGIN) * scale;
                window.set_position(tauri::PhysicalPosition::new(x.round(), y.round()))?;
            }
            show_without_focus(&window)?;
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("Glowtune Lite card could not start");
}

/// Shown without taking the keyboard from whatever is being used.
fn show_without_focus(window: &tauri::WebviewWindow) -> tauri::Result<()> {
    #[cfg(windows)]
    {
        use windows::Win32::UI::WindowsAndMessaging::{SW_SHOWNOACTIVATE, ShowWindow};
        // Tauri's window handle type is from another version of `windows`.
        let handle = windows::Win32::Foundation::HWND(window.hwnd()?.0 as _);
        // SAFETY: shows our own window.
        unsafe {
            let _ = ShowWindow(handle, SW_SHOWNOACTIVATE);
        }
        Ok(())
    }
    #[cfg(not(windows))]
    window.show()
}
