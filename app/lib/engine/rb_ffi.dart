import 'dart:ffi';
import 'dart:io';

import 'package:ffi/ffi.dart';
import 'package:path/path.dart' as p;

typedef _EngineNewC = Pointer<Void> Function();
typedef _EngineNewD = Pointer<Void> Function();
typedef _EngineFreeC = Void Function(Pointer<Void>);
typedef _EngineFreeD = void Function(Pointer<Void>);
typedef _CommandC = Pointer<Utf8> Function(Pointer<Void>, Pointer<Utf8>);
typedef _CommandD = Pointer<Utf8> Function(Pointer<Void>, Pointer<Utf8>);
typedef _StringFreeC = Void Function(Pointer<Utf8>);
typedef _StringFreeD = void Function(Pointer<Utf8>);
typedef _U64C = Uint64 Function(Pointer<Void>);
typedef _U64D = int Function(Pointer<Void>);
typedef _U32C = Uint32 Function(Pointer<Void>);
typedef _U32D = int Function(Pointer<Void>);
typedef _I32C = Int32 Function(Pointer<Void>);
typedef _I32D = int Function(Pointer<Void>);
typedef _F64C = Double Function(Pointer<Void>);
typedef _F64D = double Function(Pointer<Void>);

/// Thin `dart:ffi` binding to the Rust engine's C ABI (`engine/ffi`).
///
/// One instance per isolate. The engine handle is a plain address (`int`) so
/// it can be passed to `Isolate.run` for long-running commands.
class RbFfi {
  RbFfi._(DynamicLibrary lib)
      : _engineNew = lib.lookupFunction<_EngineNewC, _EngineNewD>('rb_engine_new'),
        _engineFree = lib.lookupFunction<_EngineFreeC, _EngineFreeD>('rb_engine_free'),
        _command = lib.lookupFunction<_CommandC, _CommandD>('rb_engine_command'),
        _stringFree = lib.lookupFunction<_StringFreeC, _StringFreeD>('rb_string_free'),
        _position = lib.lookupFunction<_U64C, _U64D>('rb_transport_position'),
        _seconds = lib.lookupFunction<_F64C, _F64D>('rb_transport_seconds'),
        _sampleRate = lib.lookupFunction<_U32C, _U32D>('rb_transport_sample_rate'),
        _isPlaying = lib.lookupFunction<_I32C, _I32D>('rb_transport_is_playing'),
        _duration = lib.lookupFunction<_F64C, _F64D>('rb_transport_duration');

  static RbFfi? _instance;
  static String? _resolvedPath;

  /// The binding for this isolate (opens the dynamic library on first use).
  static RbFfi get instance => _instance ??= RbFfi._(_open());

  /// Path of the loaded library, once loaded.
  static String? get libraryPath => _resolvedPath;

  final _EngineNewD _engineNew;
  final _EngineFreeD _engineFree;
  final _CommandD _command;
  final _StringFreeD _stringFree;
  final _U64D _position;
  final _F64D _seconds;
  final _U32D _sampleRate;
  final _I32D _isPlaying;
  final _F64D _duration;

  static DynamicLibrary _open() {
    final candidates = candidatePaths();
    for (final c in candidates) {
      if (File(c).existsSync()) {
        _resolvedPath = c;
        return DynamicLibrary.open(c);
      }
    }
    throw StateError('librb_ffi.dylib not found. Build the engine with '
        'scripts/build_engine.sh or set RHYTHMIC_BRIDGE_LIB. Searched:\n'
        '${candidates.join('\n')}');
  }

  /// Where the library is looked for, in order: `RHYTHMIC_BRIDGE_LIB`, the app
  /// bundle's Frameworks folder, next to the executable, then
  /// `engine/target/{release,debug}` walking up from the executable and the
  /// working directory (development layout).
  static List<String> candidatePaths() {
    final out = <String>[];
    final env = Platform.environment['RHYTHMIC_BRIDGE_LIB'];
    if (env != null && env.isNotEmpty) out.add(env);
    final exeDir = p.dirname(Platform.resolvedExecutable);
    out.add(p.normalize(p.join(exeDir, '..', 'Frameworks', 'librb_ffi.dylib')));
    out.add(p.join(exeDir, 'librb_ffi.dylib'));
    for (final start in [exeDir, Directory.current.path]) {
      var dir = start;
      for (var i = 0; i < 8; i++) {
        for (final profile in ['release', 'debug']) {
          out.add(p.join(dir, 'engine', 'target', profile, 'librb_ffi.dylib'));
        }
        final parent = p.dirname(dir);
        if (parent == dir) break;
        dir = parent;
      }
    }
    return out;
  }

  int engineNew() => _engineNew().address;

  void engineFree(int engine) {
    if (engine != 0) _engineFree(Pointer<Void>.fromAddress(engine));
  }

  /// Sends one JSON command and returns the JSON response string.
  String command(int engine, String json) {
    final req = json.toNativeUtf8();
    try {
      final res = _command(Pointer<Void>.fromAddress(engine), req);
      if (res == nullptr) return '{"ok":false,"error":"engine returned null"}';
      try {
        return res.toDartString();
      } finally {
        _stringFree(res);
      }
    } finally {
      malloc.free(req);
    }
  }

  int transportPosition(int engine) => _position(Pointer<Void>.fromAddress(engine));
  double transportSeconds(int engine) => _seconds(Pointer<Void>.fromAddress(engine));
  int transportSampleRate(int engine) => _sampleRate(Pointer<Void>.fromAddress(engine));
  bool transportIsPlaying(int engine) => _isPlaying(Pointer<Void>.fromAddress(engine)) != 0;
  double transportDuration(int engine) => _duration(Pointer<Void>.fromAddress(engine));
}
