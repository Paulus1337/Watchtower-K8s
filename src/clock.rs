pub(crate) const DAY: u64 = 86_400;
pub(crate) const MONTH: u64 = 2_592_000;
const SHAPE: &[u8] = b"0000-00-00T00:00:00Z";

pub fn format(seconds: u64) -> String {
    let (days, rest) = (seconds / DAY + 719_468, seconds % DAY);
    let (era, day_of_era) = (days / 146_097, days % 146_097);
    let year_of_era = (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted + 2) / 5 + 1;
    let month = if shifted < 10 { shifted + 3 } else { shifted - 9 };
    let year = year_of_era + era * 400 + u64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z", rest / 3600, rest % 3600 / 60, rest % 60)
}

pub fn micro(seconds: u64) -> String {
    format(seconds).replace('Z', ".000000Z")
}

pub fn parse(text: &str) -> Option<u64> {
    if text.len() != SHAPE.len() {
        return None;
    }
    let mut fields = [0u64; 6];
    let mut rest = fields.iter_mut();
    let mut field = rest.next();
    for (byte, shape) in text.bytes().zip(SHAPE) {
        match field.as_deref_mut() {
            _ if *shape != b'0' => field = rest.next(),
            Some(value) if byte.is_ascii_digit() => *value = *value * 10 + u64::from(byte - b'0'),
            _ => return None,
        }
    }
    let [year, month, day, hour, minute, second] = fields;
    let year = year.checked_sub(u64::from(month <= 2))?;
    let shifted = if month > 2 { month - 3 } else { month + 9 };
    let day_of_year = ((153 * shifted + 2) / 5 + day).checked_sub(1)?;
    let day_of_era = year % 400 * 365 + year % 400 / 4 - year % 400 / 100 + day_of_year;
    let days = (year / 400 * 146_097 + day_of_era).checked_sub(719_468)?;
    let seconds = days * DAY + hour * 3600 + minute * 60 + second;
    (format(seconds) == text).then_some(seconds)
}

pub fn duration(text: &str) -> Option<u64> {
    let (mut total, mut number, mut digits) = (0u64, 0u64, false);
    for byte in text.bytes() {
        if byte.is_ascii_digit() {
            number = number.checked_mul(10)?.checked_add(u64::from(byte - b'0'))?;
            digits = true;
            continue;
        }
        let unit = match byte {
            _ if !digits => return None,
            b's' => 1,
            b'm' => 60,
            b'h' => 3600,
            b'd' => DAY,
            b'w' => 604_800,
            _ => return None,
        };
        total = total.checked_add(number.checked_mul(unit)?)?;
        (number, digits) = (0, false);
    }
    match (digits, number) {
        (true, 0) if total == 0 => Some(0),
        (false, _) if !text.is_empty() => Some(total),
        _ => None,
    }
}

pub fn span(seconds: u64) -> String {
    let parts = [(seconds / 3600, 'h'), (seconds % 3600 / 60, 'm'), (seconds % 60, 's')];
    let text: String =
        parts.iter().filter(|(count, _)| *count > 0).map(|(count, unit)| format!("{count}{unit}")).collect();
    if text.is_empty() { "0s".to_string() } else { text }
}
