//! Local clock text for the wallpaper. Formatting is cached for the current minute.

use native_ui::{ClockLive, ClockStyle, SceneClock};
use windows::Win32::Foundation::SYSTEMTIME;
use windows::Win32::Globalization::{
    ENUM_DATE_FORMATS_FLAGS, GetDateFormatEx, GetLocaleInfoEx, GetTimeFormatEx, LOCALE_SMONTHDAY,
    TIME_NOSECONDS, TIME_NOTIMEMARKER,
};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::core::PCWSTR;

#[derive(Default)]
pub struct WallClock {
    formatted: Option<([u16; 5], ClockText)>,
    /// The second hand and the ring as last shown.
    live: ClockLive,
}

#[derive(Default)]
struct ClockText {
    time: String,
    suffix: String,
    date: String,
}

impl WallClock {
    pub fn clear(&mut self) {
        self.formatted = None;
        self.live = ClockLive::default();
    }

    /// `song`: title and how far through it is. While `covered` the second
    /// hand and the ring stand still, so nothing is redrawn behind windows.
    pub fn scene(&mut self, style: &str, song: (&str, f64), covered: bool) -> Option<SceneClock> {
        let Some(style) = clock_style(style) else {
            self.clear();
            return None;
        };
        let local = unsafe { GetLocalTime() };
        let minute = [
            local.wYear,
            local.wMonth,
            local.wDay,
            local.wHour,
            local.wMinute,
        ];
        if self
            .formatted
            .as_ref()
            .is_none_or(|(key, _)| *key != minute)
        {
            self.formatted = Some((minute, format_clock(&local)));
        }
        let mut live = ClockLive::default();
        match style {
            ClockStyle::Dial => {
                live.hands = [local.wHour, local.wMinute, local.wSecond].map(|v| v as u8);
            }
            ClockStyle::Ring => {
                live.progress = (song.1.clamp(0.0, 1.0) * 1000.0) as u16;
                live.title = song.0.into();
            }
            _ => {}
        }
        if covered && self.live.title == live.title && self.live != ClockLive::default() {
            live = self.live.clone();
        }
        self.live = live.clone();
        let (_, text) = self.formatted.as_ref()?;
        Some(SceneClock {
            style,
            time: text.time.clone(),
            suffix: text.suffix.clone(),
            date: text.date.clone(),
            live,
            at: None,
            size: native_ui::USUAL_SIZE,
        })
    }
}

pub(crate) fn clock_style(id: &str) -> Option<ClockStyle> {
    Some(match id {
        "outline" => ClockStyle::Outline,
        "solid" => ClockStyle::Solid,
        "minimal" => ClockStyle::Minimal,
        "flip" => ClockStyle::Flip,
        "dial" => ClockStyle::Dial,
        "ring" => ClockStyle::Ring,
        _ => return None,
    })
}

fn native_text(read: impl FnOnce(&mut [u16]) -> i32) -> String {
    let mut buffer = [0; 128];
    let length = read(&mut buffer);
    if length > 0 {
        String::from_utf16_lossy(&buffer[..length as usize - 1])
    } else {
        String::new()
    }
}

fn format_clock(local: &SYSTEMTIME) -> ClockText {
    let locale = PCWSTR::null();
    let full_time = native_text(|out| unsafe {
        GetTimeFormatEx(
            locale,
            TIME_NOSECONDS,
            Some(local),
            PCWSTR::null(),
            Some(out),
        )
    });
    let digits = native_text(|out| unsafe {
        GetTimeFormatEx(
            locale,
            TIME_NOSECONDS | TIME_NOTIMEMARKER,
            Some(local),
            PCWSTR::null(),
            Some(out),
        )
    });
    let (time, suffix) = split_time(&full_time, &digits);

    let month_day =
        native_text(|out| unsafe { GetLocaleInfoEx(locale, LOCALE_SMONTHDAY, Some(out)) });
    let format = if month_day.is_empty() {
        "dddd, MMMM d".to_owned()
    } else {
        format!("dddd, {month_day}")
    };
    let format: Vec<u16> = format.encode_utf16().chain(Some(0)).collect();
    let date = native_text(|out| unsafe {
        GetDateFormatEx(
            locale,
            ENUM_DATE_FORMATS_FLAGS(0),
            Some(local),
            PCWSTR(format.as_ptr()),
            Some(out),
            PCWSTR::null(),
        )
    });
    ClockText {
        time: time.into(),
        suffix: suffix.into(),
        date,
    }
}

fn split_time<'a>(full: &'a str, digits: &'a str) -> (&'a str, &'a str) {
    let full = full.trim();
    let digits = digits.trim();
    if !digits.is_empty()
        && let Some(marker) = full
            .strip_prefix(digits)
            .or_else(|| full.strip_suffix(digits))
    {
        return (digits, marker.trim());
    }
    (full, "")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_formats_time_and_date_for_a_fixed_minute() {
        let text = format_clock(&SYSTEMTIME {
            wYear: 2026,
            wMonth: 12,
            wDayOfWeek: 0,
            wDay: 20,
            wHour: 21,
            wMinute: 4,
            ..Default::default()
        });
        assert!(!text.time.is_empty());
        assert!(!text.date.is_empty());
    }

    #[test]
    fn keeps_local_time_and_separates_the_day_period() {
        assert_eq!(split_time("9:04 AM", "9:04"), ("9:04", "AM"));
        assert_eq!(split_time("PM 9:04", "9:04"), ("9:04", "PM"));
        assert_eq!(split_time("21:04", "21:04"), ("21:04", ""));
    }
}
