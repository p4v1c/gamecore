//! The X server's own two timers: its screen saver and DPMS. They darkened films and games that ran for ten
//! minutes without a key.

use crate::{Error, Result};

const NEVER: &str = "0";

/// Stops both, where the server has them. DPMS itself stays on (`-dpms` is not used): without it the screen
/// could not be switched off by us either.
pub fn hold(xset: impl Fn(&[&str]) -> Result<String>) -> Result<()> {
    let answer = xset(&["q"])?;
    let saver = numbers_after(&answer, ["timeout:", "cycle:"]);
    // A server inside Wayland has no DPMS.
    let dpms = numbers_after(&answer, ["Standby:", "Suspend:", "Off:"]);
    if saver.is_none() && dpms.is_none() {
        return Err(Error::other("xset q names no timer"));
    }
    if saver.is_some_and(|values| values != [NEVER; 2]) {
        xset(&["s", NEVER, NEVER])?;
    }
    if dpms.is_some_and(|values| values != [NEVER; 3]) {
        xset(&["dpms", NEVER, NEVER, NEVER])?;
    }
    Ok(())
}

/// The numbers behind these words, which follow each other: `Standby: 600    Suspend: 600    Off: 600`.
fn numbers_after<'a, const N: usize>(answer: &'a str, names: [&str; N]) -> Option<[&'a str; N]> {
    answer.lines().find_map(|line| {
        let words: Vec<&str> = line.split_whitespace().collect();
        let mut found = [""; N];
        for ((pair, name), number) in words.chunks(2).zip(names).zip(&mut found) {
            match pair {
                [word, value] if *word == name && value.bytes().all(|byte| byte.is_ascii_digit()) => {
                    *number = value;
                }
                _ => return None,
            }
        }
        (words.len() == N * 2).then_some(found)
    })
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    const REAL: &str = "Screen Saver:\n  prefer blanking:  yes    allow exposures:  yes\n  timeout:  600    \
                        cycle:  600\nDPMS (Energy Star):\n  Standby: 0    Suspend: 0    Off: 900\n  DPMS is \
                        Enabled\n  Monitor is On\n";

    fn asked(answer: Result<&str>) -> (Result<()>, Vec<String>) {
        let asked = RefCell::new(Vec::new());
        let held = hold(|args| {
            asked.borrow_mut().push(args.join(" "));
            answer.clone().map(str::to_owned)
        });
        (held, asked.into_inner())
    }

    // spec 08 R23
    #[test]
    fn the_timers_stop_and_the_extension_stays() {
        assert_eq!(asked(Ok(REAL)), (Ok(()), vec!["q".into(), "s 0 0".into(), "dpms 0 0 0".into()]));
    }

    // spec 08 R23
    #[test]
    fn a_server_with_only_a_screen_saver_is_held_and_a_held_one_is_left_alone() {
        let wayland = "  timeout:  600    cycle:  600\nServer does not have the DPMS Extension\n";
        assert_eq!(asked(Ok(wayland)), (Ok(()), vec!["q".into(), "s 0 0".into()]));
        let held = "  timeout:  0    cycle:  0\n  Standby: 0    Suspend: 0    Off: 0\n";
        assert_eq!(asked(Ok(held)), (Ok(()), vec!["q".into()]));
    }

    // spec 08 R23
    #[test]
    fn a_server_that_does_not_answer_is_not_held() {
        assert!(asked(Err(Error::TimedOut)).0.is_err());
        assert!(asked(Ok("")).0.is_err());
    }
}
