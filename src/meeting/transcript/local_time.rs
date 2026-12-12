pub(in crate::meeting) struct LocalTime {
    year: i32,
    month: u32,
    day: u32,
    weekday: u32,
    hour: u32,
    minute: u32,
}

pub(in crate::meeting) fn local_tm(milliseconds: u64) -> libc::tm {
    let seconds = (milliseconds / 1_000) as libc::time_t;
    // SAFETY: `localtime_r` and `localtime_s` write only into the provided
    // zeroed `tm`.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    #[cfg(unix)]
    unsafe {
        libc::localtime_r(&seconds, &mut tm)
    };
    #[cfg(windows)]
    unsafe {
        libc::localtime_s(&mut tm, &seconds)
    };
    tm
}

impl LocalTime {
    pub(in crate::meeting) fn from_ms(milliseconds: u64) -> Self {
        let tm = local_tm(milliseconds);
        Self {
            year: tm.tm_year + 1_900,
            month: (tm.tm_mon + 1) as u32,
            day: tm.tm_mday as u32,
            weekday: tm.tm_wday as u32,
            hour: tm.tm_hour as u32,
            minute: tm.tm_min as u32,
        }
    }

    pub(in crate::meeting) fn clock(&self) -> String {
        crate::desktop::i18n::clock_time(self.hour, self.minute)
    }

    /// This time on the 12-hour clock, `2:30 PM`, for recognizing default
    /// titles written under a 12-hour preference.
    pub(in crate::meeting) fn twelve_hour_clock(&self) -> String {
        crate::desktop::i18n::twelve_hour_clock(self.hour, self.minute)
    }

    /// This time on the 24-hour clock, `14:30`, for recognizing default titles
    /// written under a 24-hour preference.
    pub(in crate::meeting) fn twenty_four_hour_clock(&self) -> String {
        crate::desktop::i18n::twenty_four_hour_clock(self.hour, self.minute)
    }

    /// `2026-10-30T14:05:00`, as the Trash records a deletion.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub(in crate::meeting) fn iso(&self) -> String {
        format!(
            "{:04}-{:02}-{:02}T{:02}:{:02}:00",
            self.year, self.month, self.day, self.hour, self.minute
        )
    }

    /// `(year, month, day)`, for grouping meetings by local day.
    pub(in crate::meeting) fn day(&self) -> (i32, u32, u32) {
        (self.year, self.month, self.day)
    }

    pub(in crate::meeting) fn date(&self) -> String {
        const WEEKDAYS: [&str; 7] = [
            "Sunday",
            "Monday",
            "Tuesday",
            "Wednesday",
            "Thursday",
            "Friday",
            "Saturday",
        ];
        const MONTHS: [&str; 12] = [
            "January",
            "February",
            "March",
            "April",
            "May",
            "June",
            "July",
            "August",
            "September",
            "October",
            "November",
            "December",
        ];
        format!(
            "{}, {} {}, {}",
            WEEKDAYS[self.weekday as usize % 7],
            MONTHS[(self.month as usize + 11) % 12],
            self.day,
            self.year
        )
    }

    pub(in crate::meeting) fn file_stamp(&self) -> String {
        format!(
            "{:04}-{:02}-{:02} {:02}{:02}",
            self.year, self.month, self.day, self.hour, self.minute
        )
    }
}
