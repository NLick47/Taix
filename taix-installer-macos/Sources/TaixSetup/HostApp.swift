import Foundation

/// 定位设置助手所在的 Taix.app（.../Taix.app/Contents/Helpers/TaixSetup.app）。
enum HostApp {
  static var embeddedOuterAppURL: URL? {
    // TaixSetup.app -> Helpers -> Contents -> Taix.app
    let outer = Bundle.main.bundleURL
      .deletingLastPathComponent()
      .deletingLastPathComponent()
      .deletingLastPathComponent()
    let executable = outer.appendingPathComponent("Contents/MacOS/Taix")
    let plistURL = outer.appendingPathComponent("Contents/Info.plist")
    guard FileManager.default.fileExists(atPath: executable.path),
      let data = try? Data(contentsOf: plistURL),
      let plist = try? PropertyListSerialization.propertyList(from: data, options: [], format: nil),
      let dict = plist as? [String: Any],
      (dict["CFBundleIdentifier"] as? String) == "com.taix.client"
    else {
      return nil
    }
    return outer
  }
}
