//! Processes AnyRAM never suggests closing: OS components, desktop shells,
//! security software and AnyRAM itself. Names are compared
//! case-insensitively. Processes owned by other users are excluded
//! separately by the recommendation rules.

use anyram_core::OsFamily;

const COMMON: &[&str] = &[
    "anyram",
    "anyram.exe",
    "anyram-desktop",
    "anyram-desktop.exe",
];

const LINUX: &[&str] = &[
    "systemd",
    "init",
    "kthreadd",
    "systemd-journald",
    "systemd-logind",
    "systemd-udevd",
    "systemd-oomd",
    "systemd-resolved",
    "dbus-daemon",
    "dbus-broker",
    "polkitd",
    "xorg",
    "xwayland",
    "gnome-shell",
    "mutter",
    "kwin_wayland",
    "kwin_x11",
    "plasmashell",
    "sway",
    "hyprland",
    "weston",
    "gdm",
    "sddm",
    "lightdm",
    "pipewire",
    "wireplumber",
    "pulseaudio",
    "networkmanager",
    "wpa_supplicant",
    "sshd",
    "agetty",
    "login",
    "udisksd",
    "upowerd",
    "earlyoom",
    "clamd",
    "freshclam",
    "auditd",
    "apparmor",
    "firewalld",
    "containerd",
    "dockerd",
];

const WINDOWS: &[&str] = &[
    "system",
    "registry",
    "secure system",
    "memory compression",
    "smss.exe",
    "csrss.exe",
    "wininit.exe",
    "winlogon.exe",
    "services.exe",
    "lsass.exe",
    "lsaiso.exe",
    "svchost.exe",
    "dwm.exe",
    "explorer.exe",
    "fontdrvhost.exe",
    "sihost.exe",
    "ctfmon.exe",
    "audiodg.exe",
    "spoolsv.exe",
    "searchindexer.exe",
    "msmpeng.exe",
    "nissrv.exe",
    "securityhealthservice.exe",
    "mpdefendercoreservice.exe",
    "smartscreen.exe",
    "taskhostw.exe",
    "runtimebroker.exe",
    "startmenuexperiencehost.exe",
    "shellexperiencehost.exe",
    "textinputhost.exe",
    "conhost.exe",
    "wudfhost.exe",
    "dashost.exe",
];

const MACOS: &[&str] = &[
    "kernel_task",
    "launchd",
    "windowserver",
    "loginwindow",
    "dock",
    "finder",
    "systemuiserver",
    "controlcenter",
    "mds",
    "mds_stores",
    "mdworker",
    "coreaudiod",
    "syspolicyd",
    "xprotect",
    "xprotectservice",
    "trustd",
    "securityd",
    "opendirectoryd",
    "configd",
    "powerd",
    "logd",
    "notifyd",
    "distnoted",
    "cfprefsd",
    "hidd",
    "coreservicesd",
    "endpointsecurityd",
];

/// Whether `name` is on the protected list for `os`.
pub fn is_protected(name: &str, os: OsFamily) -> bool {
    let n = name.trim().to_ascii_lowercase();
    let list: &[&str] = match os {
        OsFamily::Linux => LINUX,
        OsFamily::Windows => WINDOWS,
        OsFamily::Macos => MACOS,
        OsFamily::Other => &[],
    };
    COMMON.contains(&n.as_str()) || list.contains(&n.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protected_names() {
        assert!(is_protected("lsass.exe", OsFamily::Windows));
        assert!(is_protected("MsMpEng.exe", OsFamily::Windows));
        assert!(is_protected("systemd", OsFamily::Linux));
        assert!(is_protected("WindowServer", OsFamily::Macos));
        assert!(is_protected("anyram", OsFamily::Linux));
        assert!(!is_protected("firefox", OsFamily::Linux));
        assert!(!is_protected("lsass.exe", OsFamily::Linux));
    }
}
