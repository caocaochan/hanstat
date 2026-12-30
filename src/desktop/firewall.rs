//! Whether Windows Firewall lets phones reach this computer, and the button
//! that makes it do so.
//!
//! Wi-Fi sync needs incoming connections. Windows asks about them once, when
//! 夜读 first listens. If that question is closed or answered with Cancel,
//! Windows saves block rules for the exe and never asks again, and the phone
//! only sees "The computer did not answer".
//!
//! [`check`] needs no rights: it reads the firewall's rules and weighs them for
//! the network the phone comes in on, as Windows does (a matching block rule
//! wins over any allow rule, and without a rule the profile's default counts).
//! [`allow`] starts this exe again as administrator with [`ARG`], and that
//! process does [`run_helper`] and ends. The helper takes nothing from its
//! command line: it only ever allows the exe it runs from.

use std::net::Ipv4Addr;

/// The argument of the helper process that changes the rules.
#[cfg(windows)]
pub const ARG: &str = "--allow-firewall";

#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[cfg_attr(not(windows), allow(dead_code))]
pub enum Firewall {
    /// Phones get in, or there is nothing here that could tell.
    #[default]
    Open,
    /// Windows Firewall blocks 夜读 on this network.
    Blocked,
    /// "Block all incoming connections" is on, which no rule gets past.
    BlocksAll,
    /// This program is used instead of Windows Firewall; only it knows.
    Other(String),
}

impl Firewall {
    /// Phones certainly can't get in.
    pub fn blocks(&self) -> bool {
        matches!(self, Self::Blocked | Self::BlocksAll)
    }
}

/// Why [`allow`] did not work.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(not(windows), allow(dead_code))]
pub enum NotAllowed {
    /// The user said No to Windows' permission question.
    Declined,
    Failed(String),
}

#[cfg(not(windows))]
pub fn check(_: Ipv4Addr, _: &[u16]) -> Firewall {
    Firewall::Open
}

#[cfg(not(windows))]
pub fn allow() -> Result<(), NotAllowed> {
    Ok(())
}

#[cfg(windows)]
pub use platform::{allow, check, run_helper};

/// What of an inbound rule matters here.
#[cfg(any(windows, test))]
#[derive(Debug, Clone)]
struct Rule {
    allow: bool,
    /// The exe it is for; empty for every program.
    app: String,
    /// Only for a Windows service or a Store app.
    other_owner: bool,
    /// Only for connections secured by IPsec.
    secured: bool,
    /// IANA number, 256 for any.
    protocol: i32,
    ports: String,
    local: String,
    remote: String,
    interfaces: String,
    profiles: i32,
}

#[cfg(any(windows, test))]
const TCP: i32 = 6;
#[cfg(any(windows, test))]
const ANY_PROTOCOL: i32 = 256;

#[cfg(any(windows, test))]
impl Rule {
    /// Whether it decides about a phone that connects to `port` of `exe` on a
    /// network of type `profile`. A rule for only some phones or adapters
    /// counts when it allows, because someone made it for this, and not when
    /// it blocks: a warning that isn't true is worse than none.
    fn applies(&self, exe: &str, profile: i32, port: u16) -> bool {
        let every = |s: &str, all: &str| s.is_empty() || s == "*" || s.eq_ignore_ascii_case(all);
        let whole = every(&self.local, "*")
            && every(&self.interfaces, "All")
            && (every(&self.remote, "*")
                || self
                    .remote
                    .split(',')
                    .any(|a| a.trim().eq_ignore_ascii_case("LocalSubnet")));
        self.profiles & profile != 0
            && (self.protocol == TCP || self.protocol == ANY_PROTOCOL)
            && (self.app.is_empty() || same_path(&self.app, exe))
            && !self.other_owner
            && has_port(&self.ports, port)
            && if self.allow { !self.secured } else { whole }
    }
}

#[cfg(any(windows, test))]
fn same_path(a: &str, b: &str) -> bool {
    let plain = |s: &str| {
        s.trim_start_matches(r"\\?\")
            .replace('/', r"\")
            .to_lowercase()
    };
    plain(a) == plain(b)
}

/// `ports` as in a rule: `*`, or numbers and ranges with commas between.
#[cfg(any(windows, test))]
fn has_port(ports: &str, port: u16) -> bool {
    ports.is_empty()
        || ports.split(',').map(str::trim).any(|p| match p {
            "*" => true,
            _ => match p.split_once('-') {
                Some((a, b)) => a
                    .parse::<u16>()
                    .is_ok_and(|a| b.parse::<u16>().is_ok_and(|b| (a..=b).contains(&port))),
                None => p.parse() == Ok(port),
            },
        })
}

/// Whether a phone gets through to every one of `ports`.
#[cfg(any(windows, test))]
fn lets_in(rules: &[Rule], exe: &str, profile: i32, ports: &[u16], by_default: bool) -> bool {
    ports.iter().all(|&port| {
        let mut allowed = by_default;
        for rule in rules.iter().filter(|r| r.applies(exe, profile, port)) {
            if !rule.allow {
                return false;
            }
            allowed = true;
        }
        allowed
    })
}

#[cfg(windows)]
mod platform {
    use super::*;
    use windows::Networking::Connectivity::NetworkInformation;
    use windows::Win32::Foundation::{
        CloseHandle, E_FAIL, ERROR_CANCELLED, VARIANT_FALSE, VARIANT_TRUE, WAIT_OBJECT_0,
    };
    use windows::Win32::NetworkManagement::WindowsFirewall::*;
    use windows::Win32::Networking::NetworkListManager::*;
    use windows::Win32::System::Com::{
        CLSCTX_ALL, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, COINIT_MULTITHREADED,
        CoCreateInstance, CoInitializeEx, IDispatch,
    };
    use windows::Win32::System::Ole::IEnumVARIANT;
    use windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject};
    use windows::Win32::System::Variant::VARIANT;
    use windows::Win32::UI::Shell::{SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
    use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
    use windows::core::{BSTR, GUID, HSTRING, Interface, Result, w};

    /// How the rules appear in Windows' list.
    const RULE_NAME: &str = "夜读 (Wi-Fi sync)";
    const UDP: i32 = 17;

    fn exe() -> std::result::Result<String, String> {
        std::env::current_exe()
            .map(|p| p.to_string_lossy().trim_start_matches(r"\\?\").to_owned())
            .map_err(|e| e.to_string())
    }

    /// Whether a phone that connects to `ip` gets through to `ports`. What
    /// can't be read counts as open. Reads all rules, so off the UI thread.
    pub fn check(ip: Ipv4Addr, ports: &[u16]) -> Firewall {
        // The thread may be initialised in another way already, which is fine.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let Ok(exe) = exe() else {
            return Firewall::Open;
        };
        state(&exe, ip, ports).unwrap_or_default()
    }

    fn state(exe: &str, ip: Ipv4Addr, ports: &[u16]) -> Result<Firewall> {
        if let Some(name) = other_firewall() {
            return Ok(Firewall::Other(name));
        }
        let policy = policy()?;
        let profile = profile_of(ip);
        unsafe {
            if !policy.get_FirewallEnabled(profile)?.as_bool() {
                return Ok(Firewall::Open);
            }
            if policy.get_BlockAllInboundTraffic(profile)?.as_bool() {
                return Ok(Firewall::BlocksAll);
            }
            let by_default = policy.get_DefaultInboundAction(profile)? == NET_FW_ACTION_ALLOW;
            let rules: Vec<Rule> = inbound(&policy)?
                .iter()
                .filter_map(|r| read(r, exe).ok().flatten())
                .collect();
            Ok(if lets_in(&rules, exe, profile.0, ports, by_default) {
                Firewall::Open
            } else {
                Firewall::Blocked
            })
        }
    }

    fn policy() -> Result<INetFwPolicy2> {
        unsafe { CoCreateInstance(&NetFwPolicy2, None, CLSCTX_INPROC_SERVER) }
    }

    /// Norton, McAfee and the like, which tell Windows that they take over.
    fn other_firewall() -> Option<String> {
        unsafe {
            let all: INetFwProducts =
                CoCreateInstance(&NetFwProducts, None, CLSCTX_INPROC_SERVER).ok()?;
            if all.Count().ok()? == 0 {
                return None;
            }
            let name = all.Item(0).ok()?.DisplayName().ok()?.to_string();
            Some(name).filter(|n| !n.trim().is_empty())
        }
    }

    /// The type of the network that has `ip` here. Windows treats one it
    /// doesn't know as public.
    fn profile_of(ip: Ipv4Addr) -> NET_FW_PROFILE_TYPE2 {
        let category = adapter_of(ip).and_then(|adapter| unsafe {
            let networks: INetworkListManager =
                CoCreateInstance(&NetworkListManager, None, CLSCTX_ALL).ok()?;
            let connections = networks.GetNetworkConnections().ok()?;
            loop {
                let mut one = [None];
                let _ = connections.Next(&mut one, None);
                let [Some(connection)] = one else {
                    return None;
                };
                if connection.GetAdapterId().is_ok_and(|id| id == adapter) {
                    return connection.GetNetwork().ok()?.GetCategory().ok();
                }
            }
        });
        match category {
            Some(NLM_NETWORK_CATEGORY_PRIVATE) => NET_FW_PROFILE2_PRIVATE,
            Some(NLM_NETWORK_CATEGORY_DOMAIN_AUTHENTICATED) => NET_FW_PROFILE2_DOMAIN,
            _ => NET_FW_PROFILE2_PUBLIC,
        }
    }

    fn adapter_of(ip: Ipv4Addr) -> Option<GUID> {
        let ip = ip.to_string();
        NetworkInformation::GetHostNames()
            .ok()?
            .into_iter()
            .find(|h| h.RawName().is_ok_and(|n| n.to_string_lossy() == ip))?
            .IPInformation()
            .ok()?
            .NetworkAdapter()
            .ok()?
            .NetworkAdapterId()
            .ok()
    }

    /// The rules for incoming connections, also those switched off.
    fn inbound(policy: &INetFwPolicy2) -> Result<Vec<INetFwRule>> {
        let mut out = Vec::new();
        unsafe {
            let all: IEnumVARIANT = policy.Rules()?._NewEnum()?.cast()?;
            loop {
                let mut one = [VARIANT::default()];
                let mut n = 0;
                all.Next(&mut one, &mut n).ok()?;
                if n == 0 {
                    return Ok(out);
                }
                let Ok(rule) = IDispatch::try_from(&one[0]).and_then(|r| r.cast::<INetFwRule>())
                else {
                    continue;
                };
                if rule.Direction()? == NET_FW_RULE_DIR_IN {
                    out.push(rule);
                }
            }
        }
    }

    /// `None` for a rule that is off or about another program.
    fn read(rule: &INetFwRule, exe: &str) -> Result<Option<Rule>> {
        unsafe {
            if !rule.Enabled()?.as_bool() {
                return Ok(None);
            }
            // An empty one is an error for some of these.
            let text = |r: Result<BSTR>| r.map(|s| s.to_string()).unwrap_or_default();
            let app = expand(&text(rule.ApplicationName()));
            if !app.is_empty() && !same_path(&app, exe) {
                return Ok(None);
            }
            let more = rule.cast::<INetFwRule3>().ok();
            Ok(Some(Rule {
                allow: rule.Action()? == NET_FW_ACTION_ALLOW,
                // A Store app's rule names no exe, and often not its package
                // either, only the account it is for.
                other_owner: !text(rule.ServiceName()).is_empty()
                    || app.is_empty()
                        && more.as_ref().is_some_and(|m| {
                            !text(m.LocalAppPackageId()).is_empty()
                                || !text(m.LocalUserOwner()).is_empty()
                        }),
                app,
                secured: more
                    .as_ref()
                    .is_some_and(|m| m.SecureFlags().is_ok_and(|f| f != 0)),
                protocol: rule.Protocol()?,
                ports: text(rule.LocalPorts()),
                local: text(rule.LocalAddresses()),
                remote: text(rule.RemoteAddresses()),
                interfaces: text(rule.InterfaceTypes()),
                profiles: rule.Profiles()?,
            }))
        }
    }

    /// `%ProgramFiles%\…` with the variable's value.
    fn expand(path: &str) -> String {
        if let Some((name, rest)) = path.strip_prefix('%').and_then(|p| p.split_once('%'))
            && let Ok(value) = std::env::var(name)
        {
            return format!("{value}{rest}");
        }
        path.to_owned()
    }

    /// Let 夜读 through, after Windows has asked the user for permission.
    /// Waits for the answer, so off the UI thread.
    pub fn allow() -> std::result::Result<(), NotAllowed> {
        // The shell wants a thread of its own kind.
        std::thread::spawn(elevate)
            .join()
            .unwrap_or_else(|_| Err(NotAllowed::Failed("the helper crashed".to_owned())))
    }

    fn elevate() -> std::result::Result<(), NotAllowed> {
        let failed = |e: String| NotAllowed::Failed(e);
        let exe = HSTRING::from(exe().map_err(failed)?);
        let arg = HSTRING::from(ARG);
        let mut info = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS,
            lpVerb: w!("runas"),
            lpFile: windows::core::PCWSTR(exe.as_ptr()),
            lpParameters: windows::core::PCWSTR(arg.as_ptr()),
            nShow: SW_HIDE.0,
            ..Default::default()
        };
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            if let Err(e) = ShellExecuteExW(&mut info) {
                return Err(if e.code() == ERROR_CANCELLED.to_hresult() {
                    NotAllowed::Declined
                } else {
                    failed(e.message())
                });
            }
            let mut code = 1;
            let ended = WaitForSingleObject(info.hProcess, 60_000) == WAIT_OBJECT_0
                && GetExitCodeProcess(info.hProcess, &mut code).is_ok();
            let _ = CloseHandle(info.hProcess);
            match (ended, code) {
                (true, 0) => Ok(()),
                (true, code) => Err(failed(format!("error {code:#010x}"))),
                (false, _) => Err(failed("it took too long".to_owned())),
            }
        }
    }

    /// The helper process, as administrator. Its exit code is the error.
    pub fn run_helper() -> std::process::ExitCode {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let done = exe()
            .map_err(|_| E_FAIL.into())
            .and_then(|exe| let_in(&exe));
        match done {
            Ok(()) => std::process::ExitCode::SUCCESS,
            // `ExitCode` holds only a byte.
            Err(e) => std::process::exit(e.code().0),
        }
    }

    /// Switch off the rules that block `exe`, and allow it for devices on the
    /// same network, whichever type Windows gives that network: it takes most
    /// Wi-Fi for public, also at home. Rules can only be deleted by name, and
    /// another program may have the same one, so none are deleted.
    fn let_in(exe: &str) -> Result<()> {
        let policy = policy()?;
        unsafe {
            let mut missing = vec![TCP, UDP];
            for rule in inbound(&policy)? {
                let app = rule.ApplicationName().unwrap_or_default().to_string();
                if !same_path(&expand(&app), exe) {
                    continue;
                }
                if rule.Name()? == RULE_NAME {
                    let protocol = rule.Protocol()?;
                    fill_in(&rule, exe, protocol)?;
                    missing.retain(|p| *p != protocol);
                } else if rule.Action()? == NET_FW_ACTION_BLOCK {
                    rule.SetEnabled(VARIANT_FALSE)?;
                }
            }
            for protocol in missing {
                let rule: INetFwRule = CoCreateInstance(&NetFwRule, None, CLSCTX_INPROC_SERVER)?;
                rule.SetName(&BSTR::from(RULE_NAME))?;
                fill_in(&rule, exe, protocol)?;
                policy.Rules()?.Add(&rule)?;
            }
        }
        Ok(())
    }

    fn fill_in(rule: &INetFwRule, exe: &str, protocol: i32) -> Result<()> {
        unsafe {
            rule.SetDescription(&BSTR::from(
                "Lets phones and e-readers on the same network sync with 夜读.",
            ))?;
            rule.SetApplicationName(&BSTR::from(exe))?;
            rule.SetProtocol(protocol)?;
            rule.SetDirection(NET_FW_RULE_DIR_IN)?;
            rule.SetRemoteAddresses(&BSTR::from("LocalSubnet"))?;
            rule.SetProfiles(NET_FW_PROFILE2_ALL.0)?;
            rule.SetAction(NET_FW_ACTION_ALLOW)?;
            rule.SetEnabled(VARIANT_TRUE)?;
        }
        Ok(())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// Reads this computer's own rules and prints what they come to.
        /// `YEDU_FIREWALL_EXE` names another exe to ask about.
        #[test]
        #[ignore = "depends on this computer's firewall"]
        fn this_computer() {
            let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            let exe = std::env::var("YEDU_FIREWALL_EXE").unwrap_or_else(|_| exe().unwrap());
            for (name, ip) in crate::sync_backend::lan_ipv4_interfaces() {
                let start = std::time::Instant::now();
                let state = state(&exe, ip, &[41835, 41836]);
                println!(
                    "{name}: profile {}, {state:?}, {:?}",
                    profile_of(ip).0,
                    start.elapsed()
                );
                assert!(state.is_ok());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXE: &str = r"C:\Apps\yedu\hanstat.exe";
    const PRIVATE: i32 = 2;
    const PUBLIC: i32 = 4;
    const PORTS: [u16; 2] = [41835, 41836];

    fn rule(allow: bool, app: &str, profiles: i32) -> Rule {
        Rule {
            allow,
            app: app.to_owned(),
            other_owner: false,
            secured: false,
            protocol: TCP,
            ports: "*".to_owned(),
            local: "*".to_owned(),
            remote: "*".to_owned(),
            interfaces: "All".to_owned(),
            profiles,
        }
    }

    fn open(rules: &[Rule], profile: i32) -> bool {
        lets_in(rules, EXE, profile, &PORTS, false)
    }

    #[test]
    fn without_a_rule_the_default_counts() {
        assert!(!open(&[], PRIVATE));
        assert!(lets_in(&[], EXE, PRIVATE, &PORTS, true));
    }

    #[test]
    fn a_rule_counts_for_its_program_and_network_type() {
        let rules = [rule(true, r"c:\apps\YEDU\hanstat.exe", PRIVATE)];
        assert!(open(&rules, PRIVATE));
        assert!(!open(&rules, PUBLIC));
        assert!(!open(
            &[rule(true, r"C:\Old\hanstat.exe", PRIVATE)],
            PRIVATE
        ));
    }

    #[test]
    fn blocking_wins() {
        let rules = [
            rule(true, EXE, PRIVATE),
            rule(false, EXE, PRIVATE | PUBLIC),
            rule(true, EXE, PRIVATE),
        ];
        assert!(!open(&rules, PRIVATE));
        assert!(!lets_in(&rules, EXE, PRIVATE, &PORTS, true));
    }

    #[test]
    fn the_rule_the_button_adds_is_enough() {
        let mut added = rule(true, EXE, i32::MAX);
        added.remote = "LocalSubnet".to_owned();
        assert!(open(&[added.clone()], PRIVATE));
        assert!(open(&[added], PUBLIC));
    }

    #[test]
    fn rules_about_something_else_are_left_out() {
        let mut udp = rule(true, EXE, PRIVATE);
        udp.protocol = 17;
        let mut store_app = rule(true, "", PRIVATE);
        store_app.other_owner = true;
        let mut ipsec = rule(true, "", PRIVATE);
        ipsec.secured = true;
        let mut rpc = rule(true, "", PRIVATE);
        rpc.ports = "RPC".to_owned();
        assert!(!open(&[udp, store_app, ipsec, rpc], PRIVATE));
        // One blocked device is not every phone.
        let mut one = rule(false, EXE, PRIVATE);
        one.remote = "192.168.1.9/255.255.255.255".to_owned();
        assert!(open(&[rule(true, EXE, PRIVATE), one], PRIVATE));
    }

    #[test]
    fn every_port_has_to_be_open() {
        let mut some = rule(true, "", PRIVATE);
        some.ports = "80, 41835".to_owned();
        assert!(!open(&[some.clone()], PRIVATE));
        some.ports = "80,41000-42000".to_owned();
        assert!(open(&[some], PRIVATE));
    }
}
