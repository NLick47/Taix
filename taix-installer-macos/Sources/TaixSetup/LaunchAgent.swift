import Foundation

struct LaunchAgentManager {
  let paths: AppPaths
  var launchdEnabled: Bool = true

  var label: String { "com.taix.shell" }
  var domain: String { "gui/\(getuid())" }
  var serviceTarget: String { "\(domain)/\(label)" }

  func bootout(log: (String) -> Void = { _ in }) {
    guard launchdEnabled else { return }
    let result = Shell.run("/bin/launchctl", ["bootout", serviceTarget])
    if result.succeeded {
      log(L("已停止旧的登录启动项", "Unloaded previous launch agent"))
    }
  }

  func install(toolsDir: URL, log: (String) -> Void) throws {
    let fm = FileManager.default
    try fm.createDirectory(at: paths.launchAgentsDir, withIntermediateDirectories: true)
    try fm.createDirectory(at: paths.logsDir, withIntermediateDirectories: true)

    let shellPath = toolsDir.appendingPathComponent("taix-shell").path
    let plist: [String: Any] = [
      "Label": label,
      "ProgramArguments": [shellPath, "run"],
      "RunAtLoad": true,
      "KeepAlive": ["SuccessfulExit": false],
      "StandardErrorPath": paths.logsDir.appendingPathComponent("shell.err").path,
      "EnvironmentVariables": ["TAIX_EXE_DIR": toolsDir.path],
    ]

    let data = try PropertyListSerialization.data(fromPropertyList: plist, format: .xml, options: 0)
    try data.write(to: paths.launchAgentPlistURL, options: .atomic)
    try? fm.setAttributes([.posixPermissions: 0o644], ofItemAtPath: paths.launchAgentPlistURL.path)

    try? fm.removeItem(at: paths.logsDir.appendingPathComponent("shell.log"))

    guard launchdEnabled else {
      log(L("已写入登录启动项配置（跳过 launchctl）", "Wrote launch agent plist (launchctl skipped)"))
      return
    }

    // launchd 里有旧登记时 bootstrap 会报 I/O error，先清一次再装
    _ = Shell.run("/bin/launchctl", ["bootout", serviceTarget])
    _ = Shell.run("/bin/launchctl", ["enable", serviceTarget])

    var result = Shell.run("/bin/launchctl", ["bootstrap", domain, paths.launchAgentPlistURL.path])
    if !result.succeeded {
      let bootstrapError = result.trimmedStderr
      // 老版本 load -w 兜底
      result = Shell.run("/bin/launchctl", ["load", "-w", paths.launchAgentPlistURL.path])
      if !result.succeeded {
        let loadError = result.trimmedStderr
        throw InstallerError(
          L(
            "注册登录启动失败：\(bootstrapError)；\(loadError)",
            "Failed to register launch at login: \(bootstrapError); \(loadError)"
          ))
      }
    }
    log(L("已注册登录时自动启动", "Registered launch at login"))
  }

  func uninstall(log: (String) -> Void) {
    if launchdEnabled {
      _ = Shell.run("/bin/launchctl", ["bootout", serviceTarget])
    }
    if FileManager.default.fileExists(atPath: paths.launchAgentPlistURL.path) {
      try? FileManager.default.removeItem(at: paths.launchAgentPlistURL)
    }
    log(L("已移除登录启动项", "Removed launch agent"))
  }
}
