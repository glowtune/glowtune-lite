//! Global shortcuts for Lite's visual effects, lyrics timing, and Settings.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::Lite;

#[derive(Clone, Copy)]
enum Action {
    Lyrics,
    Wallpaper,
    MoveLyrics,
    Settings,
    Later,
    Earlier,
    Sync,
    Glow,
}

struct Key {
    id: &'static str,
    vk: u32,
    action: Action,
    label: &'static str,
}

impl Key {
    const fn new(id: &'static str, vk: u32, action: Action, label: &'static str) -> Self {
        Self {
            id,
            vk,
            action,
            label,
        }
    }

    fn repeats(&self) -> bool {
        matches!(self.action, Action::Later | Action::Earlier)
    }
}

const KEYS: [Key; 8] = [
    Key::new(
        "lyrics",
        b'L' as u32,
        Action::Lyrics,
        "Lyrics on / off in both layouts",
    ),
    Key::new(
        "scene",
        b'D' as u32,
        Action::Wallpaper,
        "Wallpaper on / off",
    ),
    Key::new(
        "sceneArrange",
        b'E' as u32,
        Action::MoveLyrics,
        "Arrange lyrics and open quick controls / Done",
    ),
    Key::new(
        "settings",
        b'O' as u32,
        Action::Settings,
        "Open / close Settings",
    ),
    Key::new("lyricsLater", 0xBC, Action::Later, "Lyrics later"),
    Key::new("lyricsEarlier", 0xBE, Action::Earlier, "Lyrics earlier"),
    Key::new(
        "lyricsSync",
        b'T' as u32,
        Action::Sync,
        "Sync lyrics (timing back to 0 s)",
    ),
    Key::new("glow", b'B' as u32, Action::Glow, "Edge glow on / off"),
];

/// A key the user picked as a second key for an action ("Ctrl+Shift+K").
/// The built-in Ctrl+Alt key always stays; this one works as well.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct KeyCombo {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    /// Windows virtual-key code (the browser's `keyCode`).
    pub vk: u32,
}

/// The user's custom keys, by action id ("lyrics" → Ctrl+Shift+K).
pub type Extras = BTreeMap<String, KeyCombo>;

impl KeyCombo {
    fn builtin(k: &Key) -> Self {
        Self {
            ctrl: true,
            alt: true,
            shift: false,
            vk: k.vk,
        }
    }

    fn mods(&self) -> usize {
        self.ctrl as usize + self.alt as usize + self.shift as usize
    }

    /// The key caps to show: ["Ctrl", "Shift", "K"].
    pub fn parts(&self) -> Vec<String> {
        let mut out = Vec::new();
        for (on, name) in [
            (self.ctrl, "Ctrl"),
            (self.alt, "Alt"),
            (self.shift, "Shift"),
        ] {
            if on {
                out.push(name.to_string());
            }
        }
        out.push(key_name(self.vk).unwrap_or_else(|| format!("Key {}", self.vk)));
        out
    }

    fn text(&self) -> String {
        self.parts().join("+")
    }

    /// Can this be a global key at all? Keeps typing, copy/paste and
    /// Windows' own keys working everywhere.
    pub fn check(&self) -> Result<(), String> {
        let vk = self.vk;
        if key_name(vk).is_none() {
            return Err("That key can't be a hotkey. Try a letter, number or F-key.".into());
        }
        let f13_up = (0x7C..=0x87).contains(&vk);
        let f_key = (0x70..=0x7B).contains(&vk);
        if f13_up {
            return Ok(());
        }
        if f_key {
            if self.mods() == 0 {
                return Err("Add Ctrl, Alt or Shift: F1–F12 alone are used by most apps.".into());
            }
            if self.alt && !self.ctrl && !self.shift && vk == 0x73 {
                return Err("Alt+F4 closes windows; pick another key.".into());
            }
            return Ok(());
        }
        if self.mods() < 2 {
            return Err(
                "Hold two of Ctrl, Alt and Shift with the key, so typing and copy/paste keep working."
                    .into(),
            );
        }
        if self.ctrl && self.alt && vk == 0x2E {
            return Err("Ctrl+Alt+Delete belongs to Windows.".into());
        }
        Ok(())
    }
}

/// The name on the key cap, or None when the key can't be a hotkey.
fn key_name(vk: u32) -> Option<String> {
    let named = match vk {
        0x20 => "Space",
        0x21 => "Page Up",
        0x22 => "Page Down",
        0x23 => "End",
        0x24 => "Home",
        0x25 => "←",
        0x26 => "↑",
        0x27 => "→",
        0x28 => "↓",
        0x2D => "Insert",
        0x2E => "Delete",
        0x6A => "Num *",
        0x6B => "Num +",
        0x6D => "Num −",
        0x6E => "Num .",
        0x6F => "Num /",
        _ => "",
    };
    if !named.is_empty() {
        return Some(named.into());
    }
    match vk {
        0x30..=0x39 | 0x41..=0x5A => char::from_u32(vk).map(|c| c.to_string()),
        0x60..=0x69 => Some(format!("Num {}", vk - 0x60)),
        0x70..=0x87 => Some(format!("F{}", vk - 0x6F)),
        0xBA..=0xC0 | 0xDB..=0xDE | 0xE2 => Some(oem_char(vk)),
        _ => None,
    }
}

/// Punctuation keys differ per keyboard layout: ask Windows what this one
/// types, with the US keyboard as the fallback.
fn oem_char(vk: u32) -> String {
    #[cfg(windows)]
    {
        use windows::Win32::UI::Input::KeyboardAndMouse::{MAPVK_VK_TO_CHAR, MapVirtualKeyW};
        // SAFETY: a read-only keyboard-layout query.
        let c = unsafe { MapVirtualKeyW(vk, MAPVK_VK_TO_CHAR) } & 0xFFFF;
        if let Some(c) = char::from_u32(c).filter(|c| !c.is_control() && *c != ' ') {
            return c.to_uppercase().to_string();
        }
    }
    match vk {
        0xBA => ";",
        0xBB => "=",
        0xBC => ",",
        0xBD => "-",
        0xBE => ".",
        0xBF => "/",
        0xC0 => "`",
        0xDB => "[",
        0xDC | 0xE2 => "\\",
        0xDD => "]",
        _ => "'",
    }
    .into()
}

/// Why `combo` can't be `action`'s custom key: it's a built-in key or
/// another action's custom key.
fn clash(extras: &Extras, action: &str, combo: &KeyCombo) -> Option<String> {
    if let Some(k) = KEYS.iter().find(|k| KeyCombo::builtin(k) == *combo) {
        return Some(if k.id == action {
            format!("{} is already this one's key.", combo.text())
        } else {
            format!("{} is already “{}”.", combo.text(), k.label)
        });
    }
    let (id, _) = extras.iter().find(|(id, c)| *c == combo && *id != action)?;
    let label = KEYS
        .iter()
        .find(|k| k.id == id)
        .map_or("another action", |k| k.label);
    Some(format!(
        "{} is already your key for “{label}”.",
        combo.text()
    ))
}

/// Drops custom keys a hand-edited or old settings file got wrong: unknown
/// actions, keys that can't be hotkeys, and clashes (the first one stays).
pub fn sanitize_extras(extras: &mut Extras) {
    let mut kept = Extras::new();
    for (id, combo) in std::mem::take(extras) {
        if KEYS.iter().any(|k| k.id == id)
            && combo.check().is_ok()
            && clash(&kept, &id, &combo).is_none()
        {
            kept.insert(id, combo);
        }
    }
    *extras = kept;
}

const TYPES: &str = "Your keyboard types with this";

pub fn list(lite: &Lite) -> Value {
    let settings = lite.settings();
    #[cfg(windows)]
    let notes = win::notes();
    #[cfg(not(windows))]
    let notes = BTreeMap::<(&str, bool), &str>::new();
    let stepped_back = lite
        .stepping_back
        .load(std::sync::atomic::Ordering::Relaxed);
    let inactive = if !settings.hotkeys {
        Some("Shortcuts are off")
    } else if stepped_back {
        Some("Glowtune is open")
    } else {
        None
    };

    Value::Array(
        KEYS.iter()
            .map(|k| {
                let note = inactive.or_else(|| notes.get(&(k.id, false)).copied());
                let extra = settings.hotkey_extras.get(k.id);
                json!({
                    "id": k.id,
                    "keys": KeyCombo::builtin(k).parts(),
                    "label": k.label,
                    "ok": note.is_none(),
                    "note": note,
                    "extra": extra.map(KeyCombo::parts),
                    "extraNote": extra.and_then(|_| inactive.or_else(|| notes.get(&(k.id, true)).copied())),
                })
            })
            .collect(),
    )
}

pub fn set(lite: &Lite, args: &Value) -> Value {
    match set_extra(lite, args) {
        Ok(()) => Value::Null,
        Err(err) => Value::String(err),
    }
}

fn set_extra(lite: &Lite, args: &Value) -> Result<(), String> {
    let action = args["action"]
        .as_str()
        .filter(|action| KEYS.iter().any(|k| k.id == *action))
        .ok_or("Unknown action")?;
    let combo: Option<KeyCombo> =
        serde_json::from_value(args.get("combo").ok_or("Missing shortcut")?.clone())
            .map_err(|_| "Invalid shortcut")?;
    if let Some(combo) = combo {
        combo.check()?;
        if let Some(why) = clash(&lite.settings().hotkey_extras, action, &combo) {
            return Err(why);
        }
        #[cfg(windows)]
        if win::types_with_altgr(combo) {
            return Err(TYPES.into());
        }
    }
    lite.update(|s| {
        if let Some(combo) = combo {
            s.hotkey_extras.insert(action.to_owned(), combo);
        } else {
            s.hotkey_extras.remove(action);
        }
    });
    Ok(())
}

pub fn start(lite: &Arc<Lite>) {
    #[cfg(windows)]
    {
        let lite = lite.clone();
        if let Err(err) = std::thread::Builder::new()
            .name("glowtune-lite-hotkeys".into())
            .spawn(move || win::run(lite))
        {
            tracing::warn!("Could not start shortcut thread: {err}");
        }
    }
    #[cfg(not(windows))]
    let _ = lite;
}

pub fn refresh(_lite: &Lite) {
    #[cfg(windows)]
    win::post();
}

pub fn hold(on: bool) {
    #[cfg(windows)]
    win::hold(on);
    #[cfg(not(windows))]
    let _ = on;
}

#[cfg(windows)]
mod win {
    use super::*;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::time::{Duration, Instant};
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::System::Threading::GetCurrentThreadId;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetKeyboardLayout, GetKeyboardLayoutList, HKL, HOT_KEY_MODIFIERS, MAPVK_VK_TO_VSC, MOD_ALT,
        MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MapVirtualKeyExW, RegisterHotKey, ToUnicodeEx,
        UnregisterHotKey,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetMessageW, GetWindowThreadProcessId, KillTimer, MSG, PM_NOREMOVE,
        PeekMessageW, PostThreadMessageW, SetTimer, WM_APP, WM_HOTKEY, WM_TIMER, WM_USER,
    };

    type Notes = BTreeMap<(&'static str, bool), &'static str>;

    const WM_REFRESH: u32 = WM_APP + 1;
    const HOLD_LIMIT: Duration = Duration::from_secs(30);
    static THREAD: AtomicU32 = AtomicU32::new(0);
    static NOTES: Mutex<Notes> = Mutex::new(BTreeMap::new());
    static HELD_UNTIL: Mutex<Option<Instant>> = Mutex::new(None);

    pub(super) fn notes() -> Notes {
        NOTES.lock().unwrap().clone()
    }

    pub(super) fn post() {
        let thread = THREAD.load(Ordering::Acquire);
        if thread != 0 {
            // SAFETY: Posts a private message to the shortcut thread's queue.
            unsafe {
                let _ = PostThreadMessageW(thread, WM_REFRESH, WPARAM(0), LPARAM(0));
            }
        }
    }

    pub(super) fn hold(on: bool) {
        *HELD_UNTIL.lock().unwrap() = on.then(|| Instant::now() + HOLD_LIMIT);
        post();
    }

    fn sync_timer(timer: &mut usize) {
        let mut held = HELD_UNTIL.lock().unwrap();
        let remaining = held.map(|until| until.saturating_duration_since(Instant::now()));
        // SAFETY: The shortcut thread owns this timer and receives its WM_TIMER.
        unsafe {
            if *timer != 0 {
                let _ = KillTimer(None, std::mem::take(timer));
            }
            if let Some(delay) = remaining.filter(|delay| !delay.is_zero()) {
                *timer = SetTimer(None, 0, (delay.as_millis() as u32).max(1), None);
                if *timer == 0 {
                    tracing::warn!("Could not set the shortcut recorder timeout");
                    *held = None;
                }
            } else {
                *held = None;
            }
        }
    }

    fn enabled(lite: &Lite, settings: &crate::settings::Settings) -> bool {
        settings.hotkeys
            && !lite.stepping_back.load(Ordering::Relaxed)
            && !HELD_UNTIL
                .lock()
                .unwrap()
                .is_some_and(|until| Instant::now() < until)
    }

    /// Leave typing keys free across the loaded layouts, even when focus changes.
    pub(super) fn types_with_altgr(combo: KeyCombo) -> bool {
        if !combo.ctrl || !combo.alt {
            return false;
        }
        // SAFETY: read-only keyboard queries; the buffers outlive the calls.
        unsafe {
            let fg = GetForegroundWindow();
            let thread = if fg.0.is_null() {
                0
            } else {
                GetWindowThreadProcessId(fg, None)
            };
            let mut layouts = vec![HKL::default(); GetKeyboardLayoutList(None).max(0) as usize];
            if !layouts.is_empty() {
                let count = GetKeyboardLayoutList(Some(&mut layouts)).max(0) as usize;
                layouts.truncate(count);
            }
            layouts.push(GetKeyboardLayout(thread));
            let mut keys = [0u8; 256];
            keys[0x11] = 0x80; // VK_CONTROL
            keys[0x12] = 0x80; // VK_MENU (Alt)
            keys[0xA2] = 0x80; // VK_LCONTROL
            keys[0xA5] = 0x80; // VK_RMENU (AltGr)
            if combo.shift {
                keys[0x10] = 0x80; // VK_SHIFT
                keys[0xA0] = 0x80; // VK_LSHIFT
            }
            layouts.into_iter().any(|layout| {
                let scan = MapVirtualKeyExW(combo.vk, MAPVK_VK_TO_VSC, Some(layout));
                let mut out = [0u16; 8];
                // Flag 4: don't change the keyboard's dead-key state.
                let n = ToUnicodeEx(combo.vk, scan, &keys, &mut out, 4, Some(layout));
                let len = (n.unsigned_abs() as usize).min(out.len());
                // Control characters and plain space aren't AltGr typing.
                n < 0 || out[..len].iter().any(|c| *c > 0x20)
            })
        }
    }

    fn modifiers(combo: KeyCombo) -> HOT_KEY_MODIFIERS {
        HOT_KEY_MODIFIERS(
            (MOD_CONTROL.0 * u32::from(combo.ctrl))
                | (MOD_ALT.0 * u32::from(combo.alt))
                | (MOD_SHIFT.0 * u32::from(combo.shift)),
        )
    }

    fn register(extras: &Extras, registered: &mut BTreeMap<usize, (&'static Key, KeyCombo)>) {
        let mut notes = Notes::new();
        for (i, key) in KEYS.iter().enumerate() {
            for (extra, combo) in [
                (false, Some(KeyCombo::builtin(key))),
                (true, extras.get(key.id).copied()),
            ] {
                let Some(combo) = combo else { continue };
                let id = 1 + i * 2 + usize::from(extra);
                if types_with_altgr(combo) {
                    notes.insert((key.id, extra), TYPES);
                    continue;
                }
                let mut flags = modifiers(combo);
                if !key.repeats() {
                    flags |= MOD_NOREPEAT;
                }
                // SAFETY: The thread registers its own hotkeys with unique ids.
                if unsafe { RegisterHotKey(None, id as i32, flags, combo.vk) }.is_ok() {
                    registered.insert(id, (key, combo));
                } else {
                    notes.insert((key.id, extra), "Used by another app or Windows");
                }
            }
        }
        *NOTES.lock().unwrap() = notes;
    }

    fn unregister(registered: &mut BTreeMap<usize, (&'static Key, KeyCombo)>) {
        for (id, _) in std::mem::take(registered) {
            // SAFETY: These ids were registered on this thread.
            unsafe {
                let _ = UnregisterHotKey(None, id as i32);
            }
        }
        NOTES.lock().unwrap().clear();
    }

    pub(super) fn run(lite: Arc<Lite>) {
        let mut msg = MSG::default();
        // SAFETY: Creates the queue before refresh can post to it.
        let thread = unsafe {
            let _ = PeekMessageW(&mut msg, None, WM_USER, WM_USER, PM_NOREMOVE);
            GetCurrentThreadId()
        };
        THREAD.store(thread, Ordering::Release);

        let mut registered = BTreeMap::new();
        let mut active = None;
        let mut timer = 0;
        let sync = |active: &mut Option<Extras>, registered: &mut BTreeMap<_, _>| {
            let settings = lite.settings();
            let wanted = enabled(&lite, &settings).then_some(settings.hotkey_extras);
            if *active != wanted {
                unregister(registered);
                if let Some(extras) = &wanted {
                    register(extras, registered);
                }
                *active = wanted;
            }
        };
        sync_timer(&mut timer);
        sync(&mut active, &mut registered);
        // SAFETY: Blocks on this thread's messages. Zero quits and -1 reports an error.
        while unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 > 0 {
            match msg.message {
                WM_REFRESH => {
                    sync_timer(&mut timer);
                    sync(&mut active, &mut registered);
                }
                WM_TIMER if msg.wParam.0 == timer => {
                    sync_timer(&mut timer);
                    sync(&mut active, &mut registered);
                }
                WM_HOTKEY => {
                    if let Some(&(key, combo)) = registered.get(&msg.wParam.0) {
                        let settings = lite.settings();
                        let args = msg.lParam.0 as u32 & !MOD_NOREPEAT.0;
                        let expected = if msg.wParam.0 % 2 == 0 {
                            settings.hotkey_extras.get(key.id).copied()
                        } else {
                            Some(KeyCombo::builtin(key))
                        };
                        if enabled(&lite, &settings)
                            && Some(combo) == expected
                            && args == (combo.vk << 16 | modifiers(combo).0)
                        {
                            dispatch(&lite, key.action);
                        }
                    }
                }
                _ => {}
            }
        }
        THREAD.store(0, Ordering::Release);
        if timer != 0 {
            // SAFETY: The shortcut thread owns the timer.
            unsafe {
                let _ = KillTimer(None, timer);
            }
        }
        unregister(&mut registered);
    }

    fn dispatch(lite: &Arc<Lite>, action: Action) {
        match action {
            Action::Lyrics => lite.update(|s| s.lyrics_on = !s.lyrics_on),
            Action::Wallpaper => lite.set_wall(!lite.wall_is_on()),
            Action::MoveLyrics => {
                crate::lyrics_move::toggle(lite);
            }
            Action::Settings => {
                crate::toggle_settings(&lite.app);
            }
            Action::Glow => lite.update(|s| s.glow_on = !s.glow_on),
            Action::Later | Action::Earlier | Action::Sync => {
                if lite.lyrics.shown().status == "synced" {
                    match action {
                        Action::Later => lite.lyrics.nudge(-250),
                        Action::Earlier => lite.lyrics.nudge(250),
                        _ => lite.lyrics.set_offset(0),
                    };
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extras_keep_typing_and_built_in_keys_available() {
        let valid = KeyCombo {
            ctrl: true,
            shift: true,
            vk: b'K' as u32,
            ..KeyCombo::default()
        };
        let mut extras = Extras::from([
            ("glow".into(), valid),
            ("scene".into(), valid),
            ("lyrics".into(), KeyCombo::builtin(&KEYS[0])),
            (
                "settings".into(),
                KeyCombo {
                    shift: false,
                    ..valid
                },
            ),
            (
                "unknown".into(),
                KeyCombo {
                    vk: b'J' as u32,
                    ..valid
                },
            ),
        ]);
        sanitize_extras(&mut extras);
        assert_eq!(extras, Extras::from([("glow".into(), valid)]));
        assert_eq!(valid.parts(), ["Ctrl", "Shift", "K"]);
    }

    #[test]
    fn only_timing_keys_repeat() {
        let repeating: Vec<_> = KEYS.iter().filter(|k| k.repeats()).map(|k| k.id).collect();
        assert_eq!(repeating, ["lyricsLater", "lyricsEarlier"]);
    }
}
