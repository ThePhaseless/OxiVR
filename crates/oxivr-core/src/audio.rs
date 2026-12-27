//! Which Windows wave device is the headset's sound device.

/// The number of the wave device whose name is part of `friendly`, the full name of the endpoint.
/// `names` holds the names in the order of Windows, which cuts each to 31 letters and a zero.
/// `u32::MAX` when none fits.
pub fn wave_id(friendly: &[u16], names: &[[u16; 32]]) -> u32 {
    let fits = |name: &[u16; 32]| {
        let end = name.iter().position(|&c| c == 0).unwrap_or(name.len());
        end > 0 && friendly.windows(end).any(|part| part == &name[..end])
    };
    names.iter().position(fits).map_or(u32::MAX, |id| id as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    fn name(text: &str) -> [u16; 32] {
        let mut name = [0; 32];
        for (to, from) in name.iter_mut().zip(wide(text).into_iter().take(31)) {
            *to = from;
        }
        name
    }

    #[test]
    fn the_first_name_that_fits() {
        let speakers = "Speakers (Rift Audio)";
        let names = [name("Headphones"), name(speakers), name(speakers)];
        assert_eq!(wave_id(&wide(speakers), &names), 1);
        // The name may stand anywhere in the full name.
        assert_eq!(wave_id(&wide("2- Speakers (Rift Audio)"), &names), 1);
        assert_eq!(wave_id(&wide("speakers (Rift Audio)"), &names), u32::MAX);
        assert_eq!(wave_id(&wide("Speakers"), &names), u32::MAX);
        assert_eq!(wave_id(&wide(speakers), &[]), u32::MAX);
    }

    #[test]
    fn a_name_that_windows_cut() {
        let long = "Headphones (Valve Index HMD with a long name)";
        assert_eq!(wave_id(&wide(long), &[name("Other"), name(long)]), 1);
    }

    #[test]
    fn a_name_that_is_not_ascii() {
        let polish = "Głośniki (Zestaw słuchawkowy 測試)";
        let names = [name("Glosniki"), name(polish)];
        assert_eq!(wave_id(&wide(polish), &names), 1);
    }

    #[test]
    fn an_empty_name_never_fits() {
        let names = [name(""), name("Speakers")];
        assert_eq!(wave_id(&wide("Speakers"), &names), 1);
        assert_eq!(wave_id(&wide("Speakers"), &names[..1]), u32::MAX);
        assert_eq!(wave_id(&[], &names), u32::MAX);
    }
}
