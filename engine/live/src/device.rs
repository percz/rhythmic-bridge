//! The "Rhythmic Bridge Link" Max for Live device: an audio effect that
//! passes its audio through untouched and runs `rb_link.js`, which reports
//! the Live set over UDP to the app on this machine.
//!
//! The `.amxd` file is the container Live writes for a Max Audio Effect: an
//! `ampf` header, a `meta` chunk and a `ptch` chunk holding an `mx@c` bundle
//! (the patcher JSON plus its file list). The JavaScript is not frozen into
//! the device. Max does not search a User Library device's own folder, so
//! the script is also written to Max's user Library folders
//! (`~/Documents/Max 9/Library`, `~/Documents/Max 8/Library`), which it
//! always searches.

use serde_json::{json, Value};
use std::io;
use std::path::{Path, PathBuf};

/// The device's file name.
pub const DEVICE_FILE: &str = "Rhythmic Bridge Link.amxd";
/// The script's file name (the device refers to it by this name).
pub const JS_FILE: &str = "rb_link.js";
/// Max [receive] name the instances share commands on.
pub const CMD_RECEIVE: &str = "rb_link_cmd";
/// The script itself.
pub const JS_SOURCE: &str = include_str!("../device/rb_link.js");

fn newobj(id: &str, text: &str, inlets: u32, outlets: u32, outlettype: &[&str], rect: [f64; 4]) -> Value {
    json!({"box": {
        "id": id, "maxclass": "newobj", "text": text,
        "numinlets": inlets, "numoutlets": outlets, "outlettype": outlettype,
        "patching_rect": rect,
    }})
}

fn line(src: &str, outlet: u32, dst: &str, inlet: u32) -> Value {
    json!({"patchline": {"source": [src, outlet], "destination": [dst, inlet]}})
}

/// The device's patcher.
pub fn patcher() -> Value {
    let width = 260.0;
    let boxes = vec![
        newobj("obj-1", "live.thisdevice", 1, 3, &["bang", "int", "int"], [20.0, 20.0, 90.0, 22.0]),
        newobj("obj-2", &format!("js {JS_FILE}"), 2, 3, &["", "", ""], [20.0, 90.0, 120.0, 22.0]),
        newobj("obj-3", &format!("udpsend 127.0.0.1 {}", crate::LISTEN_PORT), 1, 0, &[], [20.0, 160.0, 150.0, 22.0]),
        newobj("obj-4", &format!("udpreceive {}", crate::SEND_PORT), 1, 1, &[""], [160.0, 20.0, 110.0, 22.0]),
        newobj("obj-5", "plugin~", 2, 2, &["signal", "signal"], [320.0, 20.0, 60.0, 22.0]),
        newobj("obj-6", "plugout~", 2, 0, &[], [320.0, 160.0, 60.0, 22.0]),
        json!({"box": {
            "id": "obj-7", "maxclass": "message",
            "text": "Waiting for rb_link.js. If this stays, Max cannot find it: see docs/ABLETON_LIVE.md",
            "numinlets": 2, "numoutlets": 1, "outlettype": [""],
            "patching_rect": [160.0, 130.0, 240.0, 22.0],
            "presentation": 1, "presentation_rect": [6.0, 34.0, width - 12.0, 40.0],
        }}),
        json!({"box": {
            "id": "obj-8", "maxclass": "comment", "text": "Rhythmic Bridge Link",
            "numinlets": 1, "numoutlets": 0,
            "patching_rect": [20.0, 220.0, 160.0, 20.0], "fontsize": 12.0,
            "presentation": 1, "presentation_rect": [6.0, 6.0, width - 12.0, 20.0],
        }}),
        json!({"box": {
            "id": "obj-9", "maxclass": "comment",
            "text": "Put it on each song's track. Audio passes through unchanged; the app records this track from here when it samples it.",
            "numinlets": 1, "numoutlets": 0, "linecount": 3,
            "patching_rect": [20.0, 250.0, 240.0, 45.0],
            "presentation": 1, "presentation_rect": [6.0, 82.0, width - 12.0, 45.0],
        }}),
        // Records this track's audio (as it leaves the devices before this one) for the app.
        newobj("obj-10", "sfrecord~ 2", 2, 1, &["signal"], [320.0, 220.0, 80.0, 22.0]),
        // Commands from whichever instance holds the UDP port, shared with every instance.
        newobj("obj-11", &format!("r {CMD_RECEIVE}"), 0, 1, &[""], [160.0, 60.0, 110.0, 22.0]),
    ];
    let lines = vec![
        line("obj-1", 0, "obj-2", 0),
        line("obj-4", 0, "obj-2", 0),
        line("obj-2", 0, "obj-3", 0),
        line("obj-2", 1, "obj-7", 0),
        line("obj-5", 0, "obj-6", 0),
        line("obj-5", 1, "obj-6", 1),
        line("obj-5", 0, "obj-10", 0),
        line("obj-5", 1, "obj-10", 1),
        line("obj-2", 2, "obj-10", 0),
        line("obj-11", 0, "obj-2", 1),
    ];
    json!({"patcher": {
        "fileversion": 1,
        "appversion": {"major": 8, "minor": 6, "revision": 0, "architecture": "x64", "modernui": 1},
        "classnamespace": "box",
        "rect": [100.0, 100.0, 760.0, 420.0],
        "openrect": [0.0, 0.0, width, 169.0],
        "openinpresentation": 1,
        "default_fontsize": 10.0,
        "default_fontface": 0,
        "default_fontname": "Arial Bold",
        "gridsize": [8.0, 8.0],
        "devicewidth": width,
        "description": "Reports the Live set to the Rhythmic Bridge app (localhost only). Audio passes through.",
        "boxes": boxes,
        "lines": lines,
        "parameters": {"parameterbanks": {}},
        "project": {
            "version": 1, "creationdate": 3_691_650_497u32, "modificationdate": 3_691_650_497u32,
            "viewrect": [0.0, 0.0, 300.0, 500.0], "autoorganize": 1, "hideprojectwindow": 1,
            "showdependencies": 1, "autolocalize": 0,
            "contents": {"patchers": {}, "code": {JS_FILE: {"kind": "javascript", "local": 1}}},
            "layout": {}, "searchpath": {},
            "detailsvisible": 0, "amxdtype": 1_633_771_873u32, "readonly": 0, "devpathtype": 0,
            "devpath": ".", "sortmode": 0, "viewmode": 0, "includepackages": 0,
        },
        "autosave": 0,
    }})
}

fn field(tag: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut out = tag.to_vec();
    out.extend_from_slice(&((data.len() + 8) as u32).to_be_bytes());
    out.extend_from_slice(data);
    out
}

/// The `.amxd` bytes. `mac_time` is the modification time in seconds since
/// 1904 (Unix time + 2 082 844 800).
pub fn amxd_bytes(mac_time: u32) -> Vec<u8> {
    let mut payload = serde_json::to_vec_pretty(&patcher()).unwrap_or_default();
    payload.push(0);
    let mut fname = DEVICE_FILE.as_bytes().to_vec();
    fname.push(0);
    while !fname.len().is_multiple_of(4) {
        fname.push(0);
    }
    let mut entry = field(b"type", b"JSON");
    entry.extend(field(b"fnam", &fname));
    entry.extend(field(b"sz32", &(payload.len() as u32).to_be_bytes()));
    entry.extend(field(b"of32", &16u32.to_be_bytes()));
    entry.extend(field(b"vers", &0u32.to_be_bytes()));
    entry.extend(field(b"flag", &0x11u32.to_be_bytes()));
    entry.extend(field(b"mdat", &mac_time.to_be_bytes()));
    let dlst = field(b"dlst", &field(b"dire", &entry));
    let mut bundle = b"mx@c".to_vec();
    for v in [16u32, 0, 16 + payload.len() as u32] {
        bundle.extend_from_slice(&v.to_be_bytes());
    }
    bundle.extend(payload);
    bundle.extend(dlst);
    let mut out = Vec::with_capacity(bundle.len() + 32);
    out.extend_from_slice(b"ampf");
    out.extend_from_slice(&4u32.to_le_bytes());
    out.extend_from_slice(b"aaaa"); // audio effect
    out.extend_from_slice(b"meta");
    out.extend_from_slice(&4u32.to_le_bytes());
    out.extend_from_slice(&7u32.to_le_bytes());
    out.extend_from_slice(b"ptch");
    out.extend_from_slice(&(bundle.len() as u32).to_le_bytes());
    out.extend(bundle);
    out
}

/// Write the device and its script into `dir` (created if needed), and the
/// script into every Max user Library folder ([`max_library_dirs`]). Existing
/// files of the same names are replaced; nothing else is touched.
pub fn install(dir: &Path) -> io::Result<Vec<PathBuf>> {
    std::fs::create_dir_all(dir)?;
    let unix = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let mac = (unix + 2_082_844_800) as u32;
    let device = dir.join(DEVICE_FILE);
    let js = dir.join(JS_FILE);
    std::fs::write(&device, amxd_bytes(mac))?;
    std::fs::write(&js, JS_SOURCE)?;
    let mut files = vec![device, js];
    for lib in max_library_dirs() {
        std::fs::create_dir_all(&lib)?;
        let f = lib.join(JS_FILE);
        std::fs::write(&f, JS_SOURCE)?;
        files.push(f);
    }
    Ok(files)
}

/// `~/Documents/Max N/Library` for each Max version that has a user folder.
pub fn max_library_dirs() -> Vec<PathBuf> {
    let Some(home) = std::env::var_os("HOME") else { return Vec::new() };
    let docs = PathBuf::from(home).join("Documents");
    ["Max 9", "Max 8"].iter().map(|v| docs.join(v)).filter(|d| d.is_dir()).map(|d| d.join("Library")).collect()
}

/// Where Live keeps Max Audio Effect presets in the User Library.
pub fn default_install_dir() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(PathBuf::from(home).join("Music/Ableton/User Library/Presets/Audio Effects/Max Audio Effect/Rhythmic Bridge"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn container_lengths_are_consistent() {
        let b = amxd_bytes(0);
        assert_eq!(&b[0..4], b"ampf");
        assert_eq!(&b[8..12], b"aaaa");
        assert_eq!(&b[12..16], b"meta");
        assert_eq!(&b[24..28], b"ptch");
        let len = u32::from_le_bytes([b[28], b[29], b[30], b[31]]) as usize;
        assert_eq!(b.len(), 32 + len);
        let bundle = &b[32..];
        assert_eq!(&bundle[0..4], b"mx@c");
        let dlst_at = u32::from_be_bytes([bundle[12], bundle[13], bundle[14], bundle[15]]) as usize;
        assert_eq!(&bundle[dlst_at..dlst_at + 4], b"dlst");
        // The patcher JSON parses and names the script.
        let json = &bundle[16..dlst_at - 1];
        let v: Value = serde_json::from_slice(json).expect("patcher JSON");
        assert!(v.to_string().contains(&format!("js {JS_FILE}")));
    }

    #[test]
    fn script_is_plain_es5() {
        for bad in ["=>", "`"] {
            assert!(!JS_SOURCE.contains(bad), "Max's js object is ES5: found {bad:?}");
        }
        let words: Vec<&str> = JS_SOURCE.split(|c: char| !c.is_ascii_alphanumeric() && c != '_').collect();
        for bad in ["let", "const", "class"] {
            assert!(!words.contains(&bad), "Max's js object is ES5: found {bad:?}");
        }
    }
}
