//! The two forms in which a publisher proves that it has a custom topic's access key: the key, and
//! a shared access signature made with it.

use std::time::{Duration, SystemTime};

use azure_double_provider::form;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use ring::hmac;

/// Whether `sent` is `key`, in a time that doesn't depend on how much of it matches.
pub(crate) fn is_key(sent: &[u8], key: &str) -> bool {
    let with = hmac::Key::new(hmac::HMAC_SHA256, key.as_bytes());
    let expected = hmac::sign(&with, key.as_bytes());
    hmac::verify(&with, sent, expected.as_ref()).is_ok()
}

/// Whether `token`, a shared access signature `r=<resource>&e=<expiration>&s=<signature>`, is
/// signed with `key`, names the topic `id`, and expires after `now`. The three fields come in that
/// order, once each, so that nothing outside the signed text is read. The signature is the base64
/// HMAC-SHA256, keyed with the key's base64 bytes, of the text before `&s=`, as
/// `EventGridSasBuilder` in `Azure.Messaging.EventGrid` 5.0.0 writes it
/// (<https://github.com/Azure/azure-sdk-for-net/blob/5caa16f29e5953d7c2fcd5949168ed1bc1e48c91/sdk/eventgrid/Azure.Messaging.EventGrid/src/EventGridSasBuilder.cs#L64-L90>).
pub(crate) fn holds(token: &str, key: &str, id: &str, now: SystemTime) -> bool {
    let parts: Vec<&str> = token.split('&').collect();
    let &[resource, expiration, signature] = parts.as_slice() else {
        return false;
    };
    let (Some(resource), Some(expiration), Some(signature)) = (
        value(resource, "r"),
        value(expiration, "e"),
        value(signature, "s"),
    ) else {
        return false;
    };
    let Some((unsigned, _)) = token.rsplit_once('&') else {
        return false;
    };
    // The Python client adds `?apiVersion=` to an endpoint that already has a query, so a later
    // `?` separates fields too.
    let names_topic = resource.split_once('?').is_some_and(|(_, query)| {
        form::fields(&query.replace('?', "&"))
            .get("topic")
            .is_some_and(|topic| topic.eq_ignore_ascii_case(id))
    });
    let current = expires(&expiration).is_some_and(|expires| expires > now);
    let (Ok(key), Ok(signature)) = (STANDARD.decode(key), STANDARD.decode(signature)) else {
        return false;
    };
    let key = hmac::Key::new(hmac::HMAC_SHA256, &key);
    names_topic && current && hmac::verify(&key, unsigned.as_bytes(), &signature).is_ok()
}

/// The decoded value of `field` when its name is `name`.
fn value(field: &str, name: &str) -> Option<String> {
    field
        .starts_with(&format!("{name}="))
        .then(|| form::fields(field).remove(name))?
}

/// The time that `text` names, in a form that a released client writes:
///
/// - .NET writes `12/27/2026 9:00:00 PM +00:00` with the `en-US` culture, and
///   `12/27/2026 21:00:00 +00:00` with the invariant one. Some cultures put a narrow no-break
///   space before `PM`.
/// - JavaScript writes `12/27/2026 9:00:00 PM`, in UTC.
/// - Python writes `2026-12-27 21:00:00.123456+00:00`, with no fraction for a whole second and no
///   offset for a time without a zone.
fn expires(text: &str) -> Option<SystemTime> {
    let mut parts = text.split_whitespace();
    let (date, time) = (parts.next()?, parts.next()?);
    let (year, month, day, time, offset, meridiem) = if date.contains('/') {
        let [month, day, year] = numbers(date, '/')?;
        let (meridiem, offset) = match (parts.next(), parts.next()) {
            (Some(offset), None) if offset.starts_with(['+', '-']) => (None, Some(offset)),
            (meridiem, offset) => (meridiem, offset),
        };
        (year, month, day, time, offset, meridiem)
    } else {
        let [year, month, day] = numbers(date, '-')?;
        let zone = time.find(['+', '-']).unwrap_or(time.len());
        let (time, offset) = time.split_at(zone);
        let time = time.split_once('.').map_or(time, |(whole, _)| whole);
        let offset = Some(offset).filter(|offset| !offset.is_empty());
        (year, month, day, time, offset, None)
    };
    if parts.next().is_some() {
        return None;
    }
    let [hour, minute, second] = numbers(time, ':')?;
    let hour = match meridiem {
        None => hour,
        Some(_) if !(1..=12).contains(&hour) => return None,
        Some("AM" | "am") => hour % 12,
        Some("PM" | "pm") => hour % 12 + 12,
        Some(_) => return None,
    };
    let in_range = (1970..=9999).contains(&year)
        && (1..=12).contains(&month)
        && (1..=days_in(year, month)).contains(&day)
        && hour < 24
        && minute < 60
        && second < 60;
    if !in_range {
        return None;
    }
    let local = days_from_civil(year, month, day) * 86_400 + hour * 3_600 + minute * 60 + second;
    let seconds = local - offset.map_or(Some(0), offset_seconds)?;
    u64::try_from(seconds)
        .ok()
        .map(|seconds| SystemTime::UNIX_EPOCH + Duration::from_secs(seconds))
}

/// The seconds that an offset from UTC such as `-08:00` is ahead of it.
fn offset_seconds(offset: &str) -> Option<i64> {
    let (sign, rest) = match offset.split_at_checked(1)? {
        ("+", rest) => (1, rest),
        ("-", rest) => (-1, rest),
        _ => return None,
    };
    let [hours, minutes] = numbers(rest, ':')?;
    (hours < 24 && minutes < 60).then_some(sign * (hours * 3_600 + minutes * 60))
}

/// The `N` numbers of one to four digits in `text`, which `separator` separates.
fn numbers<const N: usize>(text: &str, separator: char) -> Option<[i64; N]> {
    let parts: Option<Vec<i64>> = text
        .split(separator)
        .map(|part| {
            let digits =
                (1..=4).contains(&part.len()) && part.bytes().all(|byte| byte.is_ascii_digit());
            digits.then(|| part.parse().ok())?
        })
        .collect();
    parts?.try_into().ok()
}

/// The days of `month` in `year`.
fn days_in(year: i64, month: i64) -> i64 {
    let (next_year, next) = if month == 12 {
        (year + 1, 1)
    } else {
        (year, month + 1)
    };
    days_from_civil(next_year, next, 1) - days_from_civil(year, month, 1)
}

/// The days from 1970-01-01 to the proleptic Gregorian date `year`-`month`-`day`.
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let month_index = (month + 9) % 12;
    let day_of_year = (153 * month_index + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, SystemTime};

    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD;
    use ring::hmac;

    use super::{expires, holds, is_key};

    const ID: &str =
        "/subscriptions/s/resourceGroups/g/providers/Microsoft.EventGrid/topics/orders";

    fn at(seconds: u64) -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(seconds)
    }

    #[test]
    fn reads_the_expiration_each_client_writes() {
        for text in [
            "12/27/2026 9:00:00 PM +00:00",
            "12/27/2026 9:00:00\u{202f}PM +00:00",
            "12/27/2026 21:00:00 +00:00",
            "12/27/2026 1:00:00 PM -08:00",
            "12/27/2026 9:00:00 PM",
            "2026-12-27 21:00:00+00:00",
            "2026-12-27 21:00:00.123456+00:00",
            "2026-12-27 22:30:00+01:30",
            "2026-12-27 21:00:00",
        ] {
            assert_eq!(expires(text), Some(at(1_798_405_200)), "{text}");
        }
        assert_eq!(expires("1/1/1970 12:00:00 AM +00:00"), Some(at(0)));
        assert_eq!(expires("2/29/2028 12:00:00 AM"), Some(at(1_835_395_200)));
    }

    #[test]
    fn refuses_an_expiration_that_is_no_time() {
        for text in [
            "",
            "12/27/2026",
            "never ever",
            "13/27/2026 9:00:00 PM",
            "0/27/2026 9:00:00 PM",
            "2/31/2027 9:00:00 PM",
            "2/29/2027 9:00:00 PM",
            "4/0/2027 9:00:00 PM",
            "2027-04-31 21:00:00",
            "12/27/2026 13:00:00 PM",
            "12/27/2026 9:00:00 XM",
            "12/27/2026 9:00:00 PM +00:00 more",
            "12/27/2026 9:00:00 PM 00:00",
            "12/27/2026 9:60:00 PM",
            "12/27/99999999999999999999 9:00:00 PM",
            "2026-12-27 24:00:00",
            "2026-12-27 21:00:00+99:00",
            "1969-12-31 23:59:59",
        ] {
            assert_eq!(expires(text), None, "{text}");
        }
    }

    #[test]
    fn a_key_is_only_itself() {
        assert!(is_key(b"abc", "abc"));
        for other in ["", "ab", "abcd", "ABC"] {
            assert!(!is_key(other.as_bytes(), "abc"), "{other}");
        }
    }

    #[test]
    fn a_signature_holds_only_for_its_key_topic_and_lifetime() {
        let key = STANDARD.encode([7; 32]);
        let other_key = STANDARD.encode([8; 32]);
        let encode = |text: &str| {
            text.replace('%', "%25")
                .replace('/', "%2F")
                .replace('+', "%2B")
        };
        let sign = |resource: &str| {
            let resource = encode(resource).replace('?', "%3F").replace('=', "%3D");
            let unsigned = format!("r={resource}&e=12%2F27%2F2026%209%3A00%3A00%20PM%20%2B00%3A00");
            let signer = hmac::Key::new(hmac::HMAC_SHA256, &[7; 32]);
            let signature = STANDARD.encode(hmac::sign(&signer, unsigned.as_bytes()));
            let signature = encode(&signature).replace('=', "%3D");
            format!("{unsigned}&s={signature}")
        };
        let endpoint = format!("https://localhost:7411/api/events?topic={ID}");
        let token = sign(&endpoint);
        let before = at(1_798_405_199);
        assert!(holds(&token, &key, ID, before));
        assert!(holds(&token, &key, &ID.to_uppercase(), before));
        let python = sign(&format!("{endpoint}?apiVersion=2018-01-01"));
        assert!(holds(&python, &key, ID, before));
        assert!(!holds(&token, &other_key, ID, before));
        assert!(!holds(&token, &key, &format!("{ID}2"), before));
        assert!(!holds(&token, &key, ID, at(1_798_405_200)));
        let altered = token.replace("2026", "2027");
        assert!(!holds(&altered, &key, ID, before));
        // A field outside the signed text doesn't count, and neither does a second one inside it.
        let other = encode(&format!("{endpoint}2"))
            .replace('?', "%3F")
            .replace('=', "%3D");
        for added in [
            "&e=12%2F27%2F2099%209%3A00%3A00%20PM".to_owned(),
            format!("&r={other}"),
            "&s=".to_owned(),
            "&x=1".to_owned(),
            "&".to_owned(),
        ] {
            let extended = format!("{token}{added}");
            assert!(!holds(&extended, &key, ID, at(1_798_405_200)), "{added}");
            assert!(
                !holds(&extended, &key, &format!("{ID}2"), before),
                "{added}"
            );
            assert!(!holds(&extended, &key, ID, before), "{added}");
            let prefixed = format!("{}&{token}", &added[1..]);
            assert!(!holds(&prefixed, &key, ID, before), "{prefixed}");
        }
        assert!(!holds("r=x&e=y", &key, ID, before));
        assert!(!holds("", &key, ID, before));
    }
}
