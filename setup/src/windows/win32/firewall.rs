//! Windows' firewall: our rules by name, and the question it asks when a program listens.

use anyhow::{Context, Result, bail};
use windows::{
    Win32::{
        Foundation::{ERROR_FILE_NOT_FOUND, VARIANT_BOOL},
        NetworkManagement::WindowsFirewall::{
            INetFwPolicy2, INetFwRule, NET_FW_ACTION_ALLOW, NET_FW_IP_PROTOCOL_TCP, NET_FW_PROFILE_TYPE2,
            NET_FW_PROFILE2_DOMAIN, NET_FW_PROFILE2_PRIVATE, NET_FW_PROFILE2_PUBLIC, NET_FW_RULE_DIR_IN,
            NetFwPolicy2, NetFwRule,
        },
        System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
    },
    core::BSTR,
};

/// As PowerShell names them, which is how the record of the Python edition holds them.
pub const PROFILES: [&str; 3] = ["Domain", "Private", "Public"];

fn profile(name: &str) -> Result<NET_FW_PROFILE_TYPE2> {
    Ok(match name {
        "Domain" => NET_FW_PROFILE2_DOMAIN,
        "Private" => NET_FW_PROFILE2_PRIVATE,
        "Public" => NET_FW_PROFILE2_PUBLIC,
        other => bail!("the firewall has no profile {other}"),
    })
}

fn policy() -> Result<INetFwPolicy2> {
    super::ensure_com();
    // SAFETY: COM is set up on this thread, and the class makes the interface asked for.
    unsafe { CoCreateInstance(&NetFwPolicy2, None, CLSCTX_INPROC_SERVER) }
        .context("the firewall of Windows does not answer")
}

fn rule(policy: &INetFwPolicy2, name: &str) -> Result<Option<INetFwRule>> {
    // SAFETY: the policy is live.
    let rules = unsafe { policy.Rules() }?;
    // SAFETY: the list is live and the text outlives the call.
    match unsafe { rules.Item(&BSTR::from(name)) } {
        Ok(rule) => Ok(Some(rule)),
        Err(error) if error.code() == ERROR_FILE_NOT_FOUND.to_hresult() => Ok(None),
        Err(error) => Err(error).with_context(|| format!("the firewall rule {name}")),
    }
}

/// Whether the rule of that name lets this TCP port in on private networks, and nothing more.
pub fn lets_in(name: &str, port: u16) -> Result<bool> {
    let Some(rule) = rule(&policy()?, name)? else { return Ok(false) };
    // SAFETY: the rule is live.
    let is_enabled = unsafe { rule.Enabled() }?.as_bool();
    // SAFETY: the rule is live.
    let profiles = unsafe { rule.Profiles() }?;
    // SAFETY: the rule is live.
    let protocol = unsafe { rule.Protocol() }?;
    if !is_enabled || profiles != NET_FW_PROFILE2_PRIVATE.0 || protocol != NET_FW_IP_PROTOCOL_TCP.0 {
        return Ok(false);
    }
    // SAFETY: the rule is live.
    let is_allowed = unsafe { rule.Action() }? == NET_FW_ACTION_ALLOW;
    // SAFETY: the rule is live.
    Ok(is_allowed && unsafe { rule.LocalPorts() }? == port.to_string().as_str())
}

/// Takes the place of the one of that name.
pub fn let_in(name: &str, port: u16) -> Result<()> {
    remove(name)?;
    let policy = policy()?;
    // SAFETY: COM is set up on this thread, and the class makes the interface asked for.
    let rule: INetFwRule = unsafe { CoCreateInstance(&NetFwRule, None, CLSCTX_INPROC_SERVER) }?;
    // SAFETY: the rule is live and the text outlives the call, here and below.
    unsafe { rule.SetName(&BSTR::from(name)) }?;
    // SAFETY: as above.
    unsafe { rule.SetGrouping(&BSTR::from("GameCore")) }?;
    // SAFETY: as above. The protocol comes before the port, which has no meaning without it.
    unsafe { rule.SetProtocol(NET_FW_IP_PROTOCOL_TCP.0) }?;
    // SAFETY: as above.
    unsafe { rule.SetLocalPorts(&BSTR::from(port.to_string())) }?;
    // SAFETY: as above.
    unsafe { rule.SetDirection(NET_FW_RULE_DIR_IN) }?;
    // SAFETY: as above.
    unsafe { rule.SetProfiles(NET_FW_PROFILE2_PRIVATE.0) }?;
    // SAFETY: as above.
    unsafe { rule.SetAction(NET_FW_ACTION_ALLOW) }?;
    // SAFETY: as above.
    unsafe { rule.SetEnabled(VARIANT_BOOL::from(true)) }?;
    // SAFETY: the policy is live.
    let rules = unsafe { policy.Rules() }?;
    // SAFETY: both are live.
    unsafe { rules.Add(&rule) }.with_context(|| format!("the firewall rule {name} cannot be made"))
}

/// Every rule of that name.
pub fn remove(name: &str) -> Result<()> {
    let policy = policy()?;
    while rule(&policy, name)?.is_some() {
        // SAFETY: the policy is live.
        let rules = unsafe { policy.Rules() }?;
        // SAFETY: the list is live and the text outlives the call.
        unsafe { rules.Remove(&BSTR::from(name)) }
            .with_context(|| format!("the firewall rule {name} cannot be removed"))?;
    }
    Ok(())
}

/// Whether Windows asks, over the screen, when a program is kept from listening.
pub fn asks(name: &str) -> Result<bool> {
    let profile = profile(name)?;
    // SAFETY: the policy is live.
    Ok(!unsafe { policy()?.get_NotificationsDisabled(profile) }?.as_bool())
}

pub fn set_asks(name: &str, asks: bool) -> Result<()> {
    let profile = profile(name)?;
    // SAFETY: the policy is live.
    unsafe { policy()?.put_NotificationsDisabled(profile, VARIANT_BOOL::from(!asks)) }?;
    Ok(())
}
