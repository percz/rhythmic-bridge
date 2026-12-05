import Cocoa
import FlutterMacOS

class MainFlutterWindow: NSWindow {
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

    super.awakeFromNib()
  }
}
