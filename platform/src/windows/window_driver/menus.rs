//! The menus of a window, through UI Automation. Qt keeps the items of a closed menu to itself: each menu on
//! the way is opened first, as a player would, and closed after.

use std::{
    thread,
    time::{Duration, Instant},
};

use windows::Win32::{
    Foundation::HWND,
    System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
    UI::Accessibility::{
        CUIAutomation, IUIAutomation, IUIAutomationCondition, IUIAutomationElement,
        IUIAutomationExpandCollapsePattern, IUIAutomationInvokePattern, TreeScope_Children,
        UIA_ExpandCollapsePatternId, UIA_InvokePatternId, UIA_MenuBarControlTypeId, UIA_MenuControlTypeId,
        UIA_MenuItemControlTypeId,
    },
};

use crate::{Error, Result, Wanted, windows::com};

/// For a menu to open, and its items to be there.
const LIMIT: Duration = Duration::from_secs(4);
const LOOK_EVERY: Duration = Duration::from_millis(50);
/// Deeper than any menu.
const DEEPEST: usize = 8;

struct Menus {
    of_all: IUIAutomationCondition,
}

pub fn press(window: HWND, path: &[Wanted<'_>]) -> Result<()> {
    com::ensure();
    // SAFETY: COM is ready on this thread.
    let automation: IUIAutomation =
        unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER) }.map_err(Error::other)?;
    // SAFETY: a plain call.
    let of_all = unsafe { automation.CreateTrueCondition() }.map_err(Error::other)?;
    // SAFETY: a window that is gone is an error.
    let from = unsafe { automation.ElementFromHandle(window) }.map_err(Error::other)?;
    let menus = Menus { of_all };
    let mut opened = None;
    let done = menus.walk(from, path, &mut opened);
    // The menus below the first one close with it.
    if let Some(menu) = opened {
        // SAFETY: a plain call.
        let _ = unsafe { menu.Collapse() };
    }
    done
}

impl Menus {
    fn walk(
        &self,
        from: IUIAutomationElement,
        path: &[Wanted<'_>],
        opened: &mut Option<IUIAutomationExpandCollapsePattern>,
    ) -> Result<()> {
        let Some((last, before)) = path.split_last() else { return Ok(()) };
        let mut at = from;
        for step in before {
            at = self.wait_for(&at, *step)?;
            // SAFETY: the interface is the one of this pattern.
            let menu: IUIAutomationExpandCollapsePattern =
                unsafe { at.GetCurrentPatternAs(UIA_ExpandCollapsePatternId) }.map_err(Error::other)?;
            // SAFETY: a plain call.
            unsafe { menu.Expand() }.map_err(Error::other)?;
            opened.get_or_insert(menu);
        }
        let item = self.wait_for(&at, *last)?;
        // SAFETY: the interface is the one of this pattern.
        let button: IUIAutomationInvokePattern =
            unsafe { item.GetCurrentPatternAs(UIA_InvokePatternId) }.map_err(Error::other)?;
        // SAFETY: a plain call.
        unsafe { button.Invoke() }.map_err(Error::other)
    }

    fn wait_for(&self, parent: &IUIAutomationElement, wanted: Wanted<'_>) -> Result<IUIAutomationElement> {
        let end = Instant::now() + LIMIT;
        loop {
            if let Some(item) = self.item(parent, wanted, 0).map_err(Error::other)? {
                return Ok(item);
            }
            if Instant::now() >= end {
                return Err(Error::other("no such menu item"));
            }
            thread::sleep(LOOK_EVERY);
        }
    }

    fn item(
        &self,
        parent: &IUIAutomationElement,
        wanted: Wanted<'_>,
        depth: usize,
    ) -> windows::core::Result<Option<IUIAutomationElement>> {
        if depth == DEEPEST {
            return Ok(None);
        }
        // SAFETY: a plain call.
        let children = unsafe { parent.FindAll(TreeScope_Children, &self.of_all) }?;
        // SAFETY: a plain call.
        for at in 0..unsafe { children.Length() }? {
            // SAFETY: below the length.
            let child = unsafe { children.GetElement(at) }?;
            // SAFETY: a plain call.
            let kind = unsafe { child.CurrentControlType() }?;
            if kind == UIA_MenuItemControlTypeId {
                // SAFETY: a plain call.
                let name = String::from_utf16_lossy(&unsafe { child.CurrentName() }?);
                if wanted(&name.replace('&', "")) {
                    return Ok(Some(child));
                }
            } else if (kind == UIA_MenuBarControlTypeId || kind == UIA_MenuControlTypeId)
                && let Some(found) = self.item(&child, wanted, depth + 1)?
            {
                return Ok(Some(found));
            }
        }
        Ok(None)
    }
}
