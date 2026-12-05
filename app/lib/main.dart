import 'package:flutter/material.dart';
import 'package:provider/provider.dart';

import 'app_shell.dart';
import 'engine/engine.dart';
import 'engine/live_controller.dart';
import 'engine/transport_clock.dart';
import 'theme.dart';

void main() {
  WidgetsFlutterBinding.ensureInitialized();
  // The TransportClock is a ValueNotifier provided on purpose without rebuilding
  // dependents: panels listen to it with ValueListenableBuilder so only the
  // painters that move repaint each frame.
  Provider.debugCheckInvalidValueType = null;
  runApp(const RhythmicBridgeApp());
}

class RhythmicBridgeApp extends StatelessWidget {
  const RhythmicBridgeApp({super.key});

  @override
  Widget build(BuildContext context) {
    return MultiProvider(
      providers: [
        ChangeNotifierProvider<EngineController>(create: (_) => EngineController()..init()),
        ChangeNotifierProvider<LiveController>(create: (ctx) => LiveController(ctx.read<EngineController>())),
        ProxyProvider<EngineController, TransportClock>(
          create: (ctx) => TransportClock(() => ctx.read<EngineController>().engineAddress),
          update: (_, _, clock) => clock!,
          dispose: (_, clock) => clock.dispose(),
        ),
      ],
      child: MaterialApp(title: 'Rhythmic Bridge', debugShowCheckedModeBanner: false, theme: buildRbTheme(), home: const AppShell()),
    );
  }
}
