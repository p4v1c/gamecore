//! What a list of rights says. Spec 11 §1.10: programs with every right on the PC are run from GameCore's
//! folders, so who may write there matters.

/// SYSTEM, the administrators, the installer of Windows itself, and "who made it" in its folders.
const TRUSTED: [&str; 7] = [
    "SY",
    "BA",
    "CO",
    "S-1-5-18",
    "S-1-5-32-544",
    "S-1-3-0",
    "S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464",
];
/// Everyone, whoever signed in, every account of the PC.
const EVERYBODY: [&str; 6] = ["WD", "AU", "BU", "S-1-1-0", "S-1-5-11", "S-1-5-32-545"];
/// To write, to add, to delete, to give rights or to take the thing for one's own.
const WRITE: u32 = 0x000D_0156;
/// To read, write, run and delete.
const MODIFY: u32 = 0x0013_01BF;

struct Entry<'a> {
    lets: bool,
    is_inherited_below: bool,
    rights: u32,
    who: &'a str,
}

/// `D:PAI(A;OICI;FA;;;SY)(A;ID;0x1200a9;;;BU)`: kind, flags, rights, two we do not use, who.
fn entries(list: &str) -> impl Iterator<Item = Entry<'_>> {
    list.split('(').skip(1).filter_map(|entry| {
        let mut parts = entry.split(')').next()?.split(';');
        let (kind, flags, rights) = (parts.next()?, parts.next()?, parts.next()?);
        Some(Entry {
            lets: kind == "A",
            is_inherited_below: flags.contains("OI") && flags.contains("CI"),
            rights: mask(rights),
            who: parts.nth(2)?,
        })
    })
}

fn mask(rights: &str) -> u32 {
    if let Some(number) = rights.strip_prefix("0x") {
        return u32::from_str_radix(number, 16).unwrap_or(0);
    }
    let pairs = rights.as_bytes().as_chunks::<2>().0;
    pairs.iter().fold(0, |all, pair| {
        all | match pair {
            b"FA" | b"GA" => 0x001F_01FF,
            b"FR" | b"GR" => 0x0012_0089,
            b"FW" | b"GW" => 0x0012_0116,
            b"FX" | b"GX" => 0x0012_00A0,
            b"SD" => 0x0001_0000,
            b"RC" => 0x0002_0000,
            b"WD" => 0x0004_0000,
            b"WO" => 0x0008_0000,
            b"CC" => 0x1,
            b"DC" => 0x2,
            b"LC" => 0x4,
            b"SW" => 0x8,
            b"RP" => 0x10,
            b"WP" => 0x20,
            b"DT" => 0x40,
            b"LO" => 0x80,
            b"CR" => 0x100,
            _ => 0,
        }
    })
}

/// Whether every account of the PC may write there, as in a folder made at the root of a drive.
pub fn is_shared(list: &str) -> bool {
    entries(list).any(|entry| entry.lets && EVERYBODY.contains(&entry.who) && entry.rights & 0x116 != 0)
}

/// Whether nobody but an administrator can change what is there.
pub fn is_for_administrators(list: &str, owner: &str) -> bool {
    TRUSTED.contains(&owner)
        && entries(list).all(|entry| !entry.lets || TRUSTED.contains(&entry.who) || entry.rights & WRITE == 0)
}

/// Whether this account may change the folder and all that comes in it.
pub fn may_modify(list: &str, sid: &str) -> bool {
    entries(list).any(|entry| {
        entry.lets && entry.is_inherited_below && is_same(entry.who, sid) && entry.rights & MODIFY == MODIFY
    })
}

/// Windows writes the administrator it came with as `LA`, whatever the name of the account.
fn is_same(who: &str, sid: &str) -> bool {
    who == sid || (who == "LA" && sid.starts_with("S-1-5-21-") && sid.ends_with("-500"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAYER: &str = "S-1-5-21-1-2-3-1001";
    /// Of `C:\GameCore`, made at the root of a drive.
    const AT_THE_ROOT: &str = "D:AI(A;ID;FA;;;BA)(A;OICIIOID;GA;;;BA)(A;ID;FA;;;SY)(A;OICIIOID;GA;;;SY)(A;OICIID;0x1200a9;;;BU)(A;ID;0x1301bf;;;AU)(A;OICIIOID;SDGXGWGR;;;AU)";
    /// Of a folder in `C:\Program Files`.
    const IN_PROGRAM_FILES: &str = "D:AI(A;ID;FA;;;S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464)(A;CIIOID;GA;;;S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464)(A;ID;FA;;;SY)(A;OICIIOID;GA;;;SY)(A;ID;FA;;;BA)(A;OICIIOID;GA;;;BA)(A;ID;0x1200a9;;;BU)(A;OICIIOID;GXGR;;;BU)(A;OICIIOID;GA;;;CO)(A;ID;0x1200a9;;;AC)";

    // spec 11 R29
    #[test]
    fn a_folder_at_the_root_of_a_drive_is_open_to_every_account() {
        assert!(is_shared(AT_THE_ROOT));
        assert!(!is_shared(IN_PROGRAM_FILES));
        assert!(!is_shared("D:PAI(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(D;OICI;FA;;;WD)"));
    }

    // spec 11 R30
    #[test]
    fn what_runs_with_every_right_is_changed_by_administrators_only() {
        assert!(is_for_administrators(IN_PROGRAM_FILES, "S-1-5-32-544"));
        assert!(!is_for_administrators(IN_PROGRAM_FILES, PLAYER));
        assert!(!is_for_administrators(AT_THE_ROOT, "S-1-5-32-544"));
        assert!(!is_for_administrators(&format!("D:(A;;0x100116;;;{PLAYER})"), "S-1-5-18"));
    }

    #[test]
    fn the_player_owns_what_comes_in_the_folder_too() {
        assert!(may_modify(&format!("D:AI(A;OICI;0x1301bf;;;{PLAYER})"), PLAYER));
        assert!(!may_modify(&format!("D:AI(A;;FA;;;{PLAYER})"), PLAYER));
        assert!(!may_modify(AT_THE_ROOT, PLAYER));
    }

    #[test]
    fn the_administrator_windows_came_with_is_known_by_its_short_name() {
        let given = "D:AI(A;OICI;0x1301bf;;;LA)";
        assert!(may_modify(given, "S-1-5-21-1-2-3-500"));
        assert!(!may_modify(given, PLAYER));
        assert!(!may_modify(given, "S-1-5-21-1-2-3-1500"));
    }
}
