//! The speed of the processor while the screen is dark, by the two lines sudo knows.

use std::{fs, path::Path};

use crate::{Error, PowerPlan, Result};

pub const FOLDER: &str = "/sys/devices/system/cpu/cpu0/cpufreq";

/// Asks root for nothing when there is nothing to change: this comes with every wake.
pub fn choose(folder: &Path, plan: &PowerPlan, run: impl Fn(&str, &[&str]) -> Result<()>) -> Result<()> {
    let wanted = match plan {
        PowerPlan::Saving => "powersave",
        PowerPlan::Full => "performance",
        PowerPlan::Named(_) => return Err(Error::Unavailable),
    };
    let read = |name| fs::read_to_string(folder.join(name)).unwrap_or_default();
    if read("scaling_governor").trim() == wanted {
        return Ok(());
    }
    // A virtual machine has none.
    if !read("scaling_available_governors").split_whitespace().any(|known| known == wanted) {
        return Err(Error::Unavailable);
    }
    run("sudo", &["-n", "cpupower", "frequency-set", "-g", wanted])
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    #[test]
    fn root_is_asked_only_for_a_change_the_processor_can_make() {
        let folder = tempfile::tempdir().unwrap();
        let asked = RefCell::new(Vec::new());
        let choose = |plan| {
            choose(folder.path(), &plan, |program, args| {
                asked.borrow_mut().push(format!("{program} {}", args.join(" ")));
                Ok(())
            })
        };
        assert_eq!(choose(PowerPlan::Saving), Err(Error::Unavailable));
        fs::write(folder.path().join("scaling_available_governors"), "performance powersave\n").unwrap();
        fs::write(folder.path().join("scaling_governor"), "performance\n").unwrap();
        assert_eq!(choose(PowerPlan::Full), Ok(()));
        assert!(asked.borrow().is_empty());
        assert_eq!(choose(PowerPlan::Saving), Ok(()));
        assert_eq!(*asked.borrow(), ["sudo -n cpupower frequency-set -g powersave"]);
    }
}
