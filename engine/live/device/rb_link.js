// Rhythmic Bridge Link: reports the Live set to the Rhythmic Bridge app,
// launches clips for it, and records the audio of the track it sits on when
// the app samples that track. Runs in Max for Live's [js] object (ES5 only).
//
// Put one on each song's track. The instances share the work:
// - one of them (the "reporter") reports the set and launches clips;
// - each records only its own track;
// - whichever holds UDP port 9018 passes the app's commands to all of them
//   through [receive rb_link_cmd].
//
// Inlet 0  <- [live.thisdevice] (bang when ready) and [udpreceive 9018]
// Inlet 1  <- [r rb_link_cmd]: commands shared between instances
// Outlet 0 -> [udpsend 127.0.0.1 9017]: OSC messages, one JSON string each
// Outlet 1 -> the status message box
// Outlet 2 -> [sfrecord~ 2]: "open <file>", 1 (start), 0 (stop)
//
// Only the local machine is involved. The device reads the set, launches or
// stops clips and records its own track when the app asks; nothing else.

autowatch = 0;
inlets = 2;
outlets = 3;

var DEVICE_VERSION = "2";
var MAX_TRACKS = 64;
var MAX_SLOTS = 32;

var me = "rb" + Math.floor(Math.random() * 1e9);
var shared = new Global("rhythmic_bridge_link");
var fast = null;
var slow = null;
var cursor = null;
var trackCount = 0;
var myTrack = -2; // index of this device's track; -1 master, -3 return, -2 unknown
var recording = null; // {seq, path, seconds, task}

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

function now() {
    return new Date().getTime();
}

function isReporter() {
    return shared.reporter === me;
}

// Become the reporter if there is none, or the last one stopped beating.
function elect() {
    if (!shared.reporter || shared.reporter === me || now() - (shared.reporterBeat || 0) > 5000) {
        shared.reporter = me;
        shared.reporterBeat = now();
    }
}

function bang() {
    start();
}

function start() {
    if (fast) return;
    cursor = new LiveAPI("live_set");
    findMyTrack();
    elect();
    hello();
    tick();
    fast = new Task(poll, this);
    fast.interval = 150;
    fast.repeat();
    slow = new Task(tick, this);
    slow.interval = 2000;
    slow.repeat();
}

function notifydeleted() {
    if (fast) fast.cancel();
    if (slow) slow.cancel();
    fast = null;
    slow = null;
    if (recording) stopRecording(false);
    if (isReporter()) shared.reporter = null;
}

// Which track this device is on, from its canonical parent's path.
function findMyTrack() {
    try {
        var p = new LiveAPI("this_device canonical_parent");
        var path = str(p.path).replace(/"/g, "");
        var m = path.match(/live_set tracks (\d+)/);
        if (m) myTrack = Number(m[1]);
        else if (path.indexOf("master_track") >= 0) myTrack = -1;
        else if (path.indexOf("return_tracks") >= 0) myTrack = -3;
    } catch (e) {
        myTrack = -2;
    }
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

// Every two seconds: say where this device is, keep the reporter role, and
// (as reporter) report the tracks and clips.
function tick() {
    if (!cursor) return;
    findMyTrack();
    elect();
    if (isReporter()) shared.reporterBeat = now();
    var name = myTrack >= 0 ? str(get("live_set tracks " + myTrack, "name")) : myTrack === -1 ? "Master" : "";
    send("/rb/here", { id: me, track: myTrack, name: name, recording: recording ? recording.seq : 0 });
    if (isReporter()) rescan();
    var where = myTrack >= 0 ? "on " + name : myTrack === -1 ? "on the Master" : "here";
    status("Rhythmic Bridge Link " + where + (isReporter() ? ", reporting " + trackCount + " tracks" : "") + (recording ? ", RECORDING" : ""));
}

// Tracks and their clips.
function rescan() {
    try {
        var n = Math.min(num(at("live_set").getcount("tracks")), MAX_TRACKS);
        trackCount = n;
        for (var t = 0; t < n; t++) {
            var tp = "live_set tracks " + t;
            var track = at(tp);
            if (!track) continue;
            var name = str(track.get("name"));
            var color = num(track.get("color"));
            var slots = Math.min(num(track.getcount("clip_slots")), MAX_SLOTS);
            var clips = [];
            for (var s = 0; s < slots; s++) {
                var sp = tp + " clip_slots " + s;
                if (num(get(sp, "has_clip")) !== 1) continue;
                var clip = at(sp + " clip");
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
            }
            send("/rb/track", { index: t, name: name, color: color, clips: clips });
        }
        send("/rb/tracks", { count: n });
    } catch (e) {
        status("Rhythmic Bridge Link: " + e);
    }
}

// Transport, playing slots and meters, several times a second (reporter only).
function poll() {
    if (!cursor || !isReporter()) return;
    try {
        var song = at("live_set");
        send("/rb/song", {
            tempo: num(song.get("tempo")),
            playing: num(song.get("is_playing")),
            beat: num(song.get("current_song_time")),
            num: num(song.get("signature_numerator")),
            den: num(song.get("signature_denominator"))
        });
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

// ---------------------------------------------------------------- recording

function startRecording(seq, track, seconds, path) {
    if (track !== myTrack) return;
    if (recording) stopRecording(false);
    recording = { seq: seq, path: path, seconds: seconds, task: null };
    outlet(2, "open", path);
    outlet(2, 1);
    send("/rb/recording", { seq: seq, track: myTrack, path: path, seconds: seconds });
    var task = new Task(finishRecording, this);
    task.schedule(seconds * 1000);
    recording.task = task;
    status("Rhythmic Bridge Link: RECORDING for the app (" + seconds + " s)");
}

function finishRecording() {
    stopRecording(true);
}

// Stop and close the file; `report` tells the app it can be read.
function stopRecording(report) {
    if (!recording) return;
    var r = recording;
    recording = null;
    if (r.task) r.task.cancel();
    outlet(2, 0);
    if (report) {
        // Give sfrecord~ a moment to finish writing the file.
        var t = new Task(function () {
            send("/rb/recorded", { seq: r.seq, track: myTrack, path: r.path });
        }, this);
        t.schedule(200);
    }
}

// ---------------------------------------------------------------- commands

function remember(seq) {
    if (!shared.seen) shared.seen = [];
    for (var i = 0; i < shared.seen.length; i++) {
        if (shared.seen[i] === seq) return false;
    }
    shared.seen.push(seq);
    if (shared.seen.length > 64) shared.seen.shift();
    return true;
}

// A command for this instance (from inlet 1, shared by every instance).
function command(a) {
    var addr = a[0];
    if (addr === "/rb/record" && a.length >= 5) startRecording(num(a[1]), num(a[2]), num(a[3]), str(a[4]));
    else if (addr === "/rb/record_stop" && a.length >= 3) {
        // a[1] is this command's id, a[2] the recording's.
        if (recording && recording.seq === num(a[2])) stopRecording(true);
    } else if (!isReporter()) return;
    else if (addr === "/rb/fire" && a.length >= 4) fire(num(a[2]), num(a[3]));
    else if (addr === "/rb/stop" && a.length >= 3) stopTrack(num(a[2]));
    else if (addr === "/rb/rescan") rescan();
}

// Inlet 0: OSC from [udpreceive] (the address is the message name), passed
// once to every instance. Inlet 1: those shared commands.
function anything() {
    if (!cursor) return;
    var a = arrayfromargs(messagename, arguments);
    if (inlet === 1) {
        command(a);
        return;
    }
    if (a.length < 2 || String(a[0]).indexOf("/rb/") !== 0) return;
    // a[1] is the command's id: several instances may hold the port.
    if (remember(num(a[1]))) messnamed.apply(this, ["rb_link_cmd"].concat(a));
}
