import Foundation

struct AppPaths {
  var installRoot: URL
  var home: URL
  var daemonSocketPath: String = "/tmp/taix_daemon.sock"
  var clientSocketPath: String = "/tmp/taix-client.sock"

  static var `default`: AppPaths {
    AppPaths(
      installRoot: URL(fileURLWithPath: "/Applications", isDirectory: true),
      home: URL(fileURLWithPath: NSHomeDirectory(), isDirectory: true)
    )
  }

  var appURL: URL { installRoot.appendingPathComponent("Taix.app", isDirectory: true) }
  var toolsURL: URL { installRoot.appendingPathComponent("TaixTools", isDirectory: true) }
  var versionMarkerURL: URL { toolsURL.appendingPathComponent(".taix-version") }

  var launchAgentsDir: URL {
    home.appendingPathComponent("Library/LaunchAgents", isDirectory: true)
  }
  var launchAgentPlistURL: URL { launchAgentsDir.appendingPathComponent("com.taix.shell.plist") }

  var libraryURL: URL { home.appendingPathComponent("Library", isDirectory: true) }
  var logsDir: URL { libraryURL.appendingPathComponent("Logs/Taix", isDirectory: true) }
  var installerLogURL: URL { logsDir.appendingPathComponent("installer.log") }
  var cachesDir: URL { libraryURL.appendingPathComponent("Caches/Taix", isDirectory: true) }
  var appSupportDir: URL {
    libraryURL.appendingPathComponent("Application Support/Taix", isDirectory: true)
  }
  var setupPreferencesURL: URL { appSupportDir.appendingPathComponent("setup.json") }

  func displayPath(_ url: URL) -> String {
    let homePath = home.standardizedFileURL.path
    let path = url.standardizedFileURL.path
    if path == homePath { return "~" }
    if path.hasPrefix(homePath + "/") {
      return "~" + String(path.dropFirst(homePath.count))
    }
    return path
  }
}
