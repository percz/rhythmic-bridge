import Cocoa
import FlutterMacOS

class MainFlutterWindow: NSWindow {
  /// Menu commands go to Dart on this channel (`app/lib/setup_menu.dart`).
  private var menuChannel: FlutterMethodChannel?

  override func awakeFromNib() {
    let flutterViewController = FlutterViewController()
    self.contentViewController = flutterViewController
    // A compact music-software layout needs room: start at 1600×1000 (or
    // the screen size if smaller) and never shrink below 1280×800.
    let screen = NSScreen.main?.visibleFrame ?? NSRect(x: 0, y: 0, width: 1600, height: 1000)
    let width = min(1600, screen.width), height = min(1000, screen.height)
    let frame = NSRect(x: screen.midX - width / 2, y: screen.midY - height / 2, width: width, height: height)
    self.setFrame(frame, display: true)
    self.contentMinSize = NSSize(width: 1280, height: 800)
    self.title = "Rhythmic Bridge"

    RegisterGeneratedPlugins(registry: flutterViewController)

    menuChannel = FlutterMethodChannel(
      name: "rhythmic_bridge/menu", binaryMessenger: flutterViewController.engine.binaryMessenger)
    // The main menu is installed once the nib has finished loading.
    DispatchQueue.main.async { [weak self] in self?.addSetupMenu() }

    super.awakeFromNib()
  }

  /// "Setup" between View and Window.
  private func addSetupMenu() {
    guard let main = NSApp.mainMenu, main.item(withTitle: "Setup") == nil else { return }
    let menu = NSMenu(title: "Setup")
    for (title, command) in [
      ("Audio Input for Sampling…", "audioInput"),
      ("Install Ableton Live Device…", "installLiveDevice"),
    ] {
      let item = NSMenuItem(title: title, action: #selector(menuCommand(_:)), keyEquivalent: "")
      item.target = self
      item.representedObject = command
      menu.addItem(item)
    }
    let top = NSMenuItem(title: "Setup", action: nil, keyEquivalent: "")
    top.submenu = menu
    let window = main.indexOfItem(withTitle: "Window")
    main.insertItem(top, at: window >= 0 ? window : main.numberOfItems)
  }

  @objc private func menuCommand(_ sender: NSMenuItem) {
    guard let command = sender.representedObject as? String else { return }
    menuChannel?.invokeMethod(command, arguments: nil)
  }
}
