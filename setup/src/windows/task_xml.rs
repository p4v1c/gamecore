//! A task of Windows as Windows wants it written.

use std::path::Path;

/// Normal, as for a program the player starts. The usual 7 goes to what the task starts too: every game would
/// get the processor, the disk and the memory after the others.
const PRIORITY: &str = "4";

pub enum Account<'a> {
    System,
    /// Runs in the sign-in of this account, and only then. `is_elevated`: with all its rights, unasked.
    Player {
        sid: &'a str,
        is_elevated: bool,
    },
}

pub enum Trigger {
    /// The delay as `PT1M`; empty for none.
    StartUp { delay: &'static str },
    /// When the account of the task signs in.
    SignIn,
}

pub struct TaskXml<'a> {
    pub description: &'a str,
    pub account: Account<'a>,
    /// `None`: only when somebody asks.
    pub trigger: Option<Trigger>,
    pub program: &'a Path,
    pub arguments: &'a str,
    pub folder: &'a Path,
}

impl TaskXml<'_> {
    pub fn text(&self) -> String {
        let (sid, principal) = match self.account {
            Account::System => {
                ("S-1-5-18", "<UserId>S-1-5-18</UserId><RunLevel>HighestAvailable</RunLevel>".to_owned())
            }
            Account::Player { sid, is_elevated } => {
                let level = if is_elevated { "HighestAvailable" } else { "LeastPrivilege" };
                let principal = format!(
                    "<UserId>{sid}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>{level}</RunLevel>"
                );
                (sid, principal)
            }
        };
        let trigger = match &self.trigger {
            None => String::new(),
            Some(Trigger::StartUp { delay: "" }) => {
                "<BootTrigger><Enabled>true</Enabled></BootTrigger>".to_owned()
            }
            Some(Trigger::StartUp { delay }) => {
                format!("<BootTrigger><Enabled>true</Enabled><Delay>{delay}</Delay></BootTrigger>")
            }
            Some(Trigger::SignIn) => {
                format!("<LogonTrigger><Enabled>true</Enabled><UserId>{sid}</UserId></LogonTrigger>")
            }
        };
        // Hours on the battery of a mini PC, days without an end; and one at a time.
        format!(
            r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
<RegistrationInfo><Description>{}</Description></RegistrationInfo>
<Triggers>{trigger}</Triggers>
<Principals><Principal id="Author">{principal}</Principal></Principals>
<Settings><MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy><DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries><StopIfGoingOnBatteries>false</StopIfGoingOnBatteries><StartWhenAvailable>true</StartWhenAvailable><IdleSettings><StopOnIdleEnd>false</StopOnIdleEnd><RestartOnIdle>false</RestartOnIdle></IdleSettings><ExecutionTimeLimit>PT0S</ExecutionTimeLimit><Priority>{PRIORITY}</Priority></Settings>
<Actions Context="Author"><Exec><Command>{}</Command><Arguments>{}</Arguments><WorkingDirectory>{}</WorkingDirectory></Exec></Actions>
</Task>"#,
            escape(self.description),
            escape(&self.program.to_string_lossy()),
            escape(self.arguments),
            escape(&self.folder.to_string_lossy()),
        )
    }

    /// Whether the task Windows gives does the same. It writes the elements in an order of its own, and leaves
    /// out those that have their usual value.
    pub fn is(&self, present: &str) -> bool {
        let wanted = self.text();
        let same = |name, usual: &str| {
            let of = |xml| element(xml, name).unwrap_or_else(|| usual.to_owned());
            of(present).eq_ignore_ascii_case(&of(&wanted))
        };
        let has = |xml: &str| (xml.contains("<LogonTrigger>"), xml.contains("<BootTrigger>"));
        has(present) == has(&wanted)
            && same("Command", "")
            && same("Arguments", "")
            && same("RunLevel", "LeastPrivilege")
            && same("Priority", "7")
            && element(principals(present), "UserId") == element(principals(&wanted), "UserId")
    }
}

fn principals(xml: &str) -> &str {
    xml.split_once("<Principals>").map_or("", |(_, rest)| rest)
}

pub fn element(xml: &str, name: &str) -> Option<String> {
    let (_, rest) = xml.split_once(&format!("<{name}>"))?;
    Some(unescape(rest.split_once(&format!("</{name}>"))?.0))
}

const MARKS: [(&str, &str); 5] =
    [("&", "&amp;"), ("<", "&lt;"), (">", "&gt;"), ("\"", "&quot;"), ("'", "&apos;")];

pub fn escape(text: &str) -> String {
    MARKS.iter().fold(text.to_owned(), |text, (mark, name)| text.replace(mark, name))
}

fn unescape(text: &str) -> String {
    MARKS.iter().rev().fold(text.to_owned(), |text, (mark, name)| text.replace(name, mark))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SID: &str = "S-1-5-21-1-2-3-1001";

    fn session<'a>(trigger: Option<Trigger>) -> TaskXml<'a> {
        TaskXml {
            description: "GameCore",
            account: Account::Player { sid: SID, is_elevated: true },
            trigger,
            program: Path::new(r"C:\Games & more\GameCore\bin\gamecore-session.exe"),
            arguments: "run",
            folder: Path::new(r"C:\Games & more\GameCore"),
        }
    }

    #[test]
    fn the_session_runs_elevated_at_the_sign_in_without_an_end() {
        let xml = session(Some(Trigger::SignIn)).text();
        assert_eq!(element(&xml, "RunLevel").as_deref(), Some("HighestAvailable"));
        assert_eq!(element(&xml, "Priority").as_deref(), Some("4"));
        assert_eq!(element(&xml, "ExecutionTimeLimit").as_deref(), Some("PT0S"));
        assert_eq!(element(&xml, "MultipleInstancesPolicy").as_deref(), Some("IgnoreNew"));
        assert_eq!(element(&xml, "DisallowStartIfOnBatteries").as_deref(), Some("false"));
        assert!(xml.contains("<Command>C:\\Games &amp; more\\GameCore\\bin\\gamecore-session.exe</Command>"));
    }

    #[test]
    fn a_task_that_differs_in_what_counts_is_made_again() {
        let task = session(Some(Trigger::SignIn));
        assert!(task.is(&task.text()));
        assert!(!task.is(&session(None).text()));
        // Of the Python edition.
        let former = task.text().replace("bin\\gamecore-session.exe", ".venv\\Scripts\\pythonw.exe");
        assert!(!task.is(&former));
        assert!(!task.is(&task.text().replace("<Priority>4</Priority>", "")));
        assert!(!task.is(&task.text().replace(SID, "S-1-5-21-1-2-3-1002")));
    }
}
