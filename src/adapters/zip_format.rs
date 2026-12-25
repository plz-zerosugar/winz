use std::time::{SystemTime, UNIX_EPOCH};

use crate::adapters::EntryMetadata;

pub const LFH_SIGNATURE: u32 = 0x0403_4b50;
pub const CDH_SIGNATURE: u32 = 0x0201_4b50;
pub const EOCD_SIGNATURE: u32 = 0x0605_4b50;
pub const ZIP64_EOCD_SIGNATURE: u32 = 0x0606_4b50;
pub const ZIP64_LOCATOR_SIGNATURE: u32 = 0x0706_4b50;

pub const EXTRA_ID_ZIP64: u16 = 0x0001;
pub const EXTRA_ID_UNICODE_PATH: u16 = 0x7075;
pub const UNICODE_PATH_VERSION: u8 = 1;

pub const HOST_OS_UNIX: u16 = 3;
pub const HOST_OS_MACOS_DARWIN: u16 = 19;

pub const GPBF_ENCRYPTED: u16 = 0x0001;
pub const GPBF_DATA_DESCRIPTOR: u16 = 0x0008;
pub const GPBF_UTF8: u16 = 0x0800;

pub const METHOD_STORE: u16 = 0;
pub const METHOD_DEFLATE: u16 = 8;

pub const ZIP64_U16_SENTINEL: u16 = 0xFFFF;
pub const ZIP64_U32_SENTINEL: u32 = 0xFFFF_FFFF;

pub const DEFAULT_DOS_TIME: u16 = 0;
pub const DEFAULT_DOS_DATE: u16 = (1 << 5) | 1; // 1980-01-01

pub fn read_u16_le(bytes: &[u8]) -> u16 {
    u16::from_le_bytes([bytes[0], bytes[1]])
}

pub fn read_u32_le(bytes: &[u8]) -> u32 {
    u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
}

pub fn read_u64_le(bytes: &[u8]) -> u64 {
    u64::from_le_bytes([
        bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
    ])
}

pub fn system_time_to_dos(time: SystemTime) -> EntryMetadata {
    let Ok(duration) = time.duration_since(UNIX_EPOCH) else {
        return EntryMetadata::default();
    };

    let total_secs = duration.as_secs();
    let days = (total_secs / 86_400) as i64;
    let secs_of_day = (total_secs % 86_400) as u32;

    let (year, month, day) = civil_from_days(days);
    if year < 1980 {
        return EntryMetadata::default();
    }
    if year > 2107 {
        return EntryMetadata {
            dos_date: encode_dos_date(2107, 12, 31),
            dos_time: encode_dos_time(23, 59, 58),
        };
    }

    let hour = secs_of_day / 3600;
    let minute = (secs_of_day % 3600) / 60;
    let second = secs_of_day % 60;

    EntryMetadata {
        dos_date: encode_dos_date(year as u32, month, day),
        dos_time: encode_dos_time(hour, minute, second),
    }
}

fn encode_dos_date(year: u32, month: u32, day: u32) -> u16 {
    (((year - 1980) as u16) << 9) | ((month as u16) << 5) | (day as u16)
}

fn encode_dos_time(hour: u32, minute: u32, second: u32) -> u16 {
    ((hour as u16) << 11) | ((minute as u16) << 5) | ((second / 2) as u16)
}

fn civil_from_days(days_since_epoch: i64) -> (i64, u32, u32) {
    let z = days_since_epoch + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = (if mp < 10 { mp + 3 } else { mp - 9 }) as u32;
    let year = if month <= 2 { y + 1 } else { y };
    (year, month, day)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn dos_datetime_converts_and_clamps_bounds() {
        assert_eq!(system_time_to_dos(UNIX_EPOCH), EntryMetadata::default());

        // 2024-02-29 13:45:30 UTC (leap day)
        let leap_day_secs = 19_782 * 86_400 + 13 * 3600 + 45 * 60 + 30;
        let meta = system_time_to_dos(UNIX_EPOCH + Duration::from_secs(leap_day_secs));
        assert_eq!(meta.dos_date, ((2024 - 1980) << 9) | (2 << 5) | 29);
        assert_eq!(meta.dos_time, (13 << 11) | (45 << 5) | 15);

        // Far future clamps to 2107-12-31 23:59:58
        let far_future = UNIX_EPOCH + Duration::from_secs(60_000 * 86_400);
        let clamped = system_time_to_dos(far_future);
        assert_eq!(clamped.dos_date, ((2107 - 1980) << 9) | (12 << 5) | 31);
        assert_eq!(clamped.dos_time, (23 << 11) | (59 << 5) | 29);
    }
}
