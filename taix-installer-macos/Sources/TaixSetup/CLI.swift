import Foundation

enum CLI {
  static func run(_ rawArguments: [String]) -> Int32 {
    var arguments = Array(rawArguments.dropFirst())
    if let index = arguments.firstIndex(of: "--cli") {
      arguments.remove(at: index)
    }

    if arguments.isEmpty || arguments.contains("--help") || arguments.contains("-h") {
      printUsage()
      return 0
    }

    let command = arguments[0]
    var root = "/Applications"
    var home = NSHomeDirectory()
    var launchdEnabled = true
    var launchAfterInstall = true
    var launchAtLogin = true
    var deleteUserData = false
    var skipStop = false

    var index = 1
    while index < arguments.count {
      switch arguments[index] {
      case "--root":
        index += 1
        if index < arguments.count { root = arguments[index] }
      case "--home":
        index += 1
        if index < arguments.count { home = arguments[index] }
      case "--no-launchd":
        launchdEnabled = false
      case "--no-start":
        launchAfterInstall = false
      case "--no-login-item":
        launchAtLogin = false
      case "--delete-data":
        deleteUserData = true
      case "--no-stop":
        skipStop = true
      default:
        fputs("未知参数：\(arguments[index])\n", stderr)
        printUsage()
        return 2
      }
      index += 1
    }

    var paths = AppPaths(
      installRoot: URL(fileURLWithPath: root, isDirectory: true),
      home: URL(fileURLWithPath: home, isDirectory: true)
    )
    if root != "/Applications" {
      let socketDir = paths.home.appendingPathComponent(".taix-test", isDirectory: true)
      paths.daemonSocketPath = socketDir.appendingPathComponent("taix_daemon.sock").path
      paths.clientSocketPath = socketDir.appendingPathComponent("taix-client.sock").path
    }
    let service = InstallerService(
      paths: paths, launchdEnabled: launchdEnabled, skipProcessStop: skipStop)

    switch command {
    case "info":
      return runInfo(service: service, paths: paths)
    case "install":
      var options = InstallOptions()
      options.launchAtLogin = launchAtLogin
      options.launchAfterInstall = launchAfterInstall
      return runInstall(service: service, kind: .fresh, options: options)
    case "uninstall":
      return runUninstall(service: service, deleteUserData: deleteUserData, paths: paths)
    default:
      fputs("未知命令：\(command)\n", stderr)
      printUsage()
      return 2
    }
  }

  private static func runInfo(service: InstallerService, paths: AppPaths) -> Int32 {
    let detection = service.detect()
    print("Installer payload: \(detection.payloadVersion ?? "?")")
    print("Install root:      \(paths.installRoot.path)")
    print(
      "Missing binaries:  \(detection.installed.missingBinaries.isEmpty ? "-" : detection.installed.missingBinaries.joined(separator: ", "))"
    )
    print("Tools exists:      \(detection.installed.toolsExists)")
    print("Installed version: \(detection.installed.version ?? "-")")
    print("Arch supported:    \(detection.archSupported)")
    print("macOS:             \(detection.osVersionText) (supported: \(detection.osSupported))")
    print("Disk required:     \(detection.diskRequiredBytes) bytes")
    print("Disk available:    \(detection.diskAvailableBytes.map(String.init) ?? "unknown") bytes")
    print(
      "Running:           \(detection.runningProcesses.isEmpty ? "-" : detection.runningProcesses.joined(separator: ", "))"
    )
    if let error = detection.payloadError {
      print("Payload error:     \(error)")
    }
    return 0
  }

  private static func makeCLIEmit() -> (InstallerEvent) -> Void {
    return { event in
      switch event {
      case .steps(let steps):
        if let active = steps.first(where: { $0.state == .running }) {
          let position = (steps.firstIndex(of: active) ?? 0) + 1
          print("==> [\(position)/\(steps.count)] \(active.title)")
          fflush(stdout)
        }
      case .progress:
        break
      case .log(let line):
        print("    \(line)")
        fflush(stdout)
      }
    }
  }

  private static func runInstall(
    service: InstallerService, kind: InstallKind, options: InstallOptions
  ) -> Int32 {
    let semaphore = DispatchSemaphore(value: 0)
    var result: Result<InstallOutcome, Error>?
    let emit = makeCLIEmit()
    Task.detached {
      do {
        result = .success(try await service.install(kind: kind, options: options, emit: emit))
      } catch {
        result = .failure(error)
      }
      semaphore.signal()
    }
    semaphore.wait()

    guard let outcomeResult = result else { return 1 }
    switch outcomeResult {
    case .success(let outcome):
      print(
        "Installed v\(outcome.version) at \(outcome.installedAt.path) (launched: \(outcome.launched))"
      )
      return 0
    case .failure(let error):
      fputs("安装失败：\((error as? InstallerError)?.message ?? error.localizedDescription)\n", stderr)
      if let logURL = service.lastLogURL {
        fputs("日志：\(logURL.path)\n", stderr)
      }
      return 1
    }
  }

  private static func runUninstall(service: InstallerService, deleteUserData: Bool, paths: AppPaths)
    -> Int32
  {
    let semaphore = DispatchSemaphore(value: 0)
    var result: Result<UninstallOutcome, Error>?
    let emit = makeCLIEmit()
    Task.detached {
      do {
        result = .success(try await service.uninstall(deleteUserData: deleteUserData, emit: emit))
      } catch {
        result = .failure(error)
      }
      semaphore.signal()
    }
    semaphore.wait()

    guard let outcomeResult = result else { return 1 }
    switch outcomeResult {
    case .success(let outcome):
      print("Uninstall complete (user data kept: \(outcome.keptUserData))")
      return 0
    case .failure(let error):
      fputs("卸载失败：\((error as? InstallerError)?.message ?? error.localizedDescription)\n", stderr)
      if let logURL = service.lastLogURL {
        fputs("日志：\(logURL.path)\n", stderr)
      }
      return 1
    }
  }

  private static func printUsage() {
    print(
      """
      Taix Setup (macOS)

      Usage:
        TaixSetup                                         启动图形设置助手
        TaixSetup --cli info                              输出安装检测信息
        TaixSetup --cli install   [options]               命令行启用后台组件
        TaixSetup --cli uninstall [options]               命令行卸载

      Options:
        --root DIR          安装目录（默认 /Applications，测试用）
        --home DIR          用户目录（默认当前用户 home，测试用）
        --no-launchd        跳过 launchctl（仍会写入 LaunchAgent plist，测试用）
        --no-start          安装完成后不启动 Taix（测试用）
        --no-login-item     不注册登录时自动启动
        --delete-data       卸载时同时删除用户数据（默认保留）
        --no-stop           跳过停止本机 Taix 进程（测试用）
      """)
  }
}
