//! What the two programs print. Only the first screen is read: a second one would need a layout, not a mode.

use crate::{DisplayMode, DisplayState};

/// `Output: 1 HDMI-A-1 <uuid>`, then its state, then ` Modes:  12:1280x800@60.00*!  13:...`: `*` is the
/// present mode and `!` the preferred one, and one mode can be both.
pub fn kscreen(answer: &str) -> Option<DisplayState> {
    let answer = without_colours(answer);
    let (_, outputs) = answer.split_once("Output:")?;
    let (name, modes) = outputs.split("Output:").find_map(|output| {
        // What follows the modes has words like these too: `HDR: disabled`.
        let (about, modes) = output.split_once("Modes:")?;
        let is_off = about.split_whitespace().any(|word| ["disabled", "disconnected"].contains(&word));
        (!is_off).then_some((about.split_whitespace().nth(1)?, modes))
    })?;
    let modes = modes.lines().next()?.split_whitespace().filter_map(|word| {
        let (id, mode) = word.split_once(':')?;
        let (size, rate) = mode.split_once('@')?;
        let (rate, is_current) = read_rate(rate)?;
        Some((read_mode(size, rate, Some(id))?, is_current))
    });
    Some(state(name, "kscreen", modes.collect()))
}

/// `HDMI-1 connected primary ...`, then one line for each size, each with its rates: `60.00*+`.
pub fn xrandr(answer: &str) -> Option<DisplayState> {
    let mut lines = answer.lines().skip_while(|line| line.split_whitespace().nth(1) != Some("connected"));
    let output = lines.next()?.split_whitespace().next()?;
    let modes = lines.take_while(|line| line.starts_with([' ', '\t'])).flat_map(|line| {
        let mut words = line.split_whitespace();
        let size = words.next().unwrap_or_default();
        words.filter_map(move |word| {
            let (rate, is_current) = read_rate(word)?;
            Some((read_mode(size, rate, None)?, is_current))
        })
    });
    Some(state(output, "xrandr", modes.collect()))
}

fn state(output: &str, tool: &'static str, modes: Vec<(DisplayMode, bool)>) -> DisplayState {
    let current = modes.iter().find(|(_, is_current)| *is_current).map(|(mode, _)| mode.clone());
    let mut modes: Vec<_> = modes.into_iter().map(|(mode, _)| mode).collect();
    // Stable: of two that look the same, the first one of the tool stays.
    modes.sort_by(|a, b| (b.width, b.height).cmp(&(a.width, a.height)).then(b.rate.total_cmp(&a.rate)));
    modes.dedup_by(|a, b| (a.width, a.height, a.rate) == (b.width, b.height, b.rate));
    DisplayState { output: output.to_owned(), modes, current, tool }
}

fn read_mode(size: &str, rate: f64, id: Option<&str>) -> Option<DisplayMode> {
    let (width, height) = size.split_once('x')?;
    let id = id.map(str::to_owned);
    Some(DisplayMode { width: width.parse().ok()?, height: height.parse().ok()?, rate, id })
}

/// The rate, and whether it is the present one.
fn read_rate(word: &str) -> Option<(f64, bool)> {
    let rate = word.trim_end_matches(['*', '+', '!']);
    Some((rate.parse().ok()?, word.get(rate.len()..)?.contains('*')))
}

fn without_colours(text: &str) -> String {
    let mut parts = text.split("\x1b[");
    let first = parts.next().unwrap_or_default().to_owned();
    parts.fold(first, |kept, part| kept + part.split_once('m').map_or(part, |(_, rest)| rest))
}

#[cfg(test)]
mod tests {
    use super::*;

    const XRANDR: &str = "Screen 0: minimum 320 x 200, current 1920 x 1080, maximum 16384 x 16384
DP-1 disconnected (normal left inverted right x axis y axis)
HDMI-1 connected primary 1920x1080+0+0 (normal left inverted right x axis y axis) 1600mm x 900mm
   3840x2160     60.00 +  59.94    30.00  
   1920x1080     60.00*   59.94  
   1920x1080i    60.00  
   720x576       50.00  
DP-2 connected 1280x1024+1920+0 (normal left inverted right x axis y axis) 376mm x 301mm
   1280x1024     75.02*+
";

    const KSCREEN: &str = "\x1b[01;32mOutput: \x1b[0;0m1 eDP-1 1a2b\n\t\x1b[01;31mdisabled\x1b[0;0m\n\tconnected\n\
\tModes:  1:1366x768@60.00!\n\
\x1b[01;32mOutput: \x1b[0;0m2 HDMI-A-1 3c4d\n\t\x1b[01;32menabled\x1b[0;0m\n\t\x1b[01;32mconnected\x1b[0;0m\n\
\t\x1b[01;33mModes: \x1b[0;0m 12:1280x800@60.00  \x1b[01;32m13:1920x1080@60.00*!\x1b[0;0m  14:1920x1080@60.00  15:3840x2160@30.00 \n\
\t\x1b[01;33mGeometry: \x1b[0;0m0,0 1920x1080\n\tHDR: disabled\n";

    fn sizes(state: &DisplayState) -> Vec<(u32, u32, f64)> {
        state.modes.iter().map(|mode| (mode.width, mode.height, mode.rate)).collect()
    }

    #[test]
    fn xrandr_gives_the_first_connected_screen() {
        let state = xrandr(XRANDR).unwrap();
        assert_eq!((state.output.as_str(), state.tool), ("HDMI-1", "xrandr"));
        let wanted = [
            (3840, 2160, 60.0),
            (3840, 2160, 59.94),
            (3840, 2160, 30.0),
            (1920, 1080, 60.0),
            (1920, 1080, 59.94),
            (720, 576, 50.0),
        ];
        assert_eq!(sizes(&state), wanted);
        assert_eq!(state.current, Some(DisplayMode { width: 1920, height: 1080, rate: 60.0, id: None }));
    }

    // spec 08 R66
    #[test]
    fn a_mode_of_kscreen_has_its_id_and_can_be_current_and_preferred() {
        let state = kscreen(KSCREEN).unwrap();
        assert_eq!((state.output.as_str(), state.tool), ("HDMI-A-1", "kscreen"));
        assert_eq!(sizes(&state), [(3840, 2160, 30.0), (1920, 1080, 60.0), (1280, 800, 60.0)]);
        assert_eq!(state.current.unwrap().id.as_deref(), Some("13"));
        let both = xrandr("A connected\n   800x600  60.32*+\n").unwrap();
        assert_eq!(both.current.unwrap().rate, 60.32);
    }

    // spec 08 R69
    #[test]
    fn no_screen_is_none() {
        assert_eq!(xrandr("Screen 0: minimum 8 x 8\nDP-1 disconnected (normal left)\n"), None);
        assert_eq!(xrandr(""), None);
        assert_eq!(kscreen(""), None);
        assert_eq!(kscreen("Output: 1 DP-1\n\tdisabled\n\tModes:  1:1x1@60.00\n"), None);
    }
}
