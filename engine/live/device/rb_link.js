// Rhythmic Bridge Link: reports the Live set to the Rhythmic Bridge app and
// launches clips for it. Runs in Max for Live's [js] object (ES5 only).
//
// Outlet 0 -> [udpsend 127.0.0.1 9017]: OSC messages, one JSON string each.
// Outlet 1 -> the status message box in the device.
// Inlet 0  <- [live.thisdevice] (bang when the device is ready) and
//             [udpreceive 9018] (/rb/fire track slot, /rb/stop track, /rb/rescan).
//
// Only the local machine is involved. The device reads the set and launches
// or stops clips when the app asks; it never changes anything else.

autowatch = 0;
inlets = 1;
outlets = 2;

var DEVICE_VERSION = "1";
var MAX_TRACKS = 64;
var MAX_SLOTS = 32;

var fast = null;
var slow = null;
var cursor = null;
var trackCount = 0;
var slotsWithClips = []; // per track: slots holding a clip, from the last scan

function str(v) {
    if (v instanceof Array) return v.join(" ");
    return v === undefined || v === null ? "" : String(v);
}

function num(v) {
    var x = v instanceof Array ? v[0] : v;
    x = Number(x);
    return isFinite(x) ? x : 0;
}

// The Live object at `path`, or null if it does not exist.
function at(path) {
    cursor.path = path;
    return Number(cursor.id) === 0 ? null : cursor;
}

function get(path, prop) {
    var o = at(path);
    return o ? o.get(prop) : null;
}

function send(address, value) {
    outlet(0, address, JSON.stringify(value));
}

function status(text) {
    outlet(1, "set", text);
}

function bang() {
    start();
}

function start() {
    if (fast) return;
    cursor = new LiveAPI("live_set");
    hello();
    rescan();
    fast = new Task(poll, this);
    fast.interval = 150;
    fast.repeat();
    slow = new Task(rescan, this);
    slow.interval = 2000;
    slow.repeat();
}

function notifydeleted() {
    if (fast) fast.cancel();
    if (slow) slow.cancel();
    fast = null;
    slow = null;
}

function hello() {
    var version = "";
    try {
        var app = new LiveAPI("live_app");
        version = num(app.call("get_major_version")) + "." + num(app.call("get_minor_version")) + "." + num(app.call("get_bugfix_version"));
    } catch (e) {
        version = "";
    }
    send("/rb/hello", { device: DEVICE_VERSION, live_version: version });
}

// Tracks and their clips: every two seconds, and when the app asks.
function rescan() {
    if (!cursor) return;
    try {
        var n = Math.min(num(at("live_set").getcount("tracks")), MAX_TRACKS);
        trackCount = n;
        slotsWithClips = [];
        for (var t = 0; t < n; t++) {
            var tp = "live_set tracks " + t;
            var track = at(tp);
            if (!track) continue;
            var name = str(track.get("name"));
            var color = num(track.get("color"));
            var slots = Math.min(num(track.getcount("clip_slots")), MAX_SLOTS);
            var clips = [];
            var used = [];
            for (var s = 0; s < slots; s++) {
                var sp = tp + " clip_slots " + s;
                if (num(get(sp, "has_clip")) !== 1) continue;
                var cp = sp + " clip";
                var clip = at(cp);
                if (!clip) continue;
                var audio = num(clip.get("is_audio_clip")) === 1;
                var file = "";
                var warp = 0;
                if (audio) {
                    try {
                        file = str(clip.get("file_path"));
                        warp = num(clip.get("warping"));
                    } catch (e2) {
                        file = "";
                    }
                }
                clips.push({ slot: s, name: str(clip.get("name")), file: file, audio: audio ? 1 : 0, warp: warp, length: num(clip.get("length")) });
                used.push(s);
            }
            slotsWithClips.push(used);
            send("/rb/track", { index: t, name: name, color: color, clips: clips });
        }
        send("/rb/tracks", { count: n });
        status("Rhythmic Bridge Link: " + n + " tracks, sending to 127.0.0.1:9017");
    } catch (e) {
        status("Rhythmic Bridge Link: " + e);
    }
}

// Transport, playing slots and meters: several times a second.
function poll() {
    if (!cursor) return;
    try {
        var song = at("live_set");
        var sig = [num(song.get("signature_numerator")), num(song.get("signature_denominator"))];
        send("/rb/song", { tempo: num(song.get("tempo")), playing: num(song.get("is_playing")), beat: num(song.get("current_song_time")), num: sig[0], den: sig[1] });
        var play = [];
        for (var t = 0; t < trackCount; t++) {
            var tp = "live_set tracks " + t;
            var track = at(tp);
            if (!track) continue;
            var p = num(track.get("playing_slot_index"));
            var f = num(track.get("fired_slot_index"));
            var m = 0;
            try {
                m = num(track.get("output_meter_level"));
            } catch (e2) {
                m = 0;
            }
            var pos = 0;
            if (p >= 0) {
                var clip = at(tp + " clip_slots " + p + " clip");
                if (clip) pos = num(clip.get("playing_position"));
            }
            play.push({ i: t, p: p, f: f, m: m, pos: pos });
        }
        send("/rb/play", play);
    } catch (e) {
        status("Rhythmic Bridge Link: " + e);
    }
}

function fire(track, slot) {
    var s = at("live_set tracks " + track + " clip_slots " + slot);
    if (s) s.call("fire");
}

function stopTrack(track) {
    var t = at("live_set tracks " + track);
    if (t) t.call("stop_all_clips");
}

// Messages from [udpreceive]: the OSC address is the message name.
function anything() {
    if (!cursor) return;
    var a = arrayfromargs(arguments);
    if (messagename === "/rb/fire" && a.length >= 2) fire(num(a[0]), num(a[1]));
    else if (messagename === "/rb/stop" && a.length >= 1) stopTrack(num(a[0]));
    else if (messagename === "/rb/rescan") rescan();
}
