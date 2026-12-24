import AppleArchive
import CryptoKit
import Darwin
import Foundation
import System

final class InstallerService {
  let paths: AppPaths
  let launchdEnabled: Bool
  let skipProcessStop: Bool

  private(set) var lastLogURL: URL?
  private var activeStagingURL: URL?
  private let stagingLock = NSLock()

  init(paths: AppPaths = .default, launchdEnabled: Bool = true, skipProcessStop: Bool = false) {
    self.paths = paths
    self.launchdEnabled = launchdEnabled
    self.skipProcessStop = skipProcessStop
  }

  func resourcesDirectory() -> URL {
    Bundle.main.resourceURL ?? Bundle.main.bundleURL
  }

  func loadPayloadInfo() throws -> PayloadInfo {
    let jsonURL = resourcesDirectory().appendingPathComponent("payload.json")
    guard let data = try? Data(contentsOf: jsonURL) else {
      throw InstallerError(
        L(
          "安装包资源缺失（payload.json），请重新下载安装器。",
          "Installer payload metadata is missing. Please download the installer again."))
    }
    do {
      return try JSONDecoder().decode(PayloadInfo.self, from: data)
    } catch {
      throw InstallerError(
        L("安装包信息无法解析，安装器可能已损坏。", "Installer metadata is invalid. The installer may be corrupted."))
    }
  }

  private func archiveURL(for info: PayloadInfo) throws -> URL {
    let name = info.archive
    guard !name.isEmpty, (name as NSString).lastPathComponent == name else {
      throw InstallerError(L("安装包信息无效，请重新下载安装器。", "Invalid installer payload description."))
    }
    let url = resourcesDirectory().appendingPathComponent(name)
    guard FileManager.default.fileExists(atPath: url.path) else {
      throw InstallerError(
        L(
          "安装包资源缺失（\(name)），请重新下载安装器。",
          "Installer payload is missing (\(name)). Please download the installer again."))
    }
    return url
  }

  func detect() -> Detection {
    var payload: PayloadInfo?
    var payloadError: String?
    do {
      payload = try loadPayloadInfo()
    } catch {
      payloadError = (error as? InstallerError)?.message ?? error.localizedDescription
    }

    let installed = installedInfo()
    let running = ProcessScanner.runningLabels()

    let osVersion = ProcessInfo.processInfo.operatingSystemVersion
    let osSupported = ProcessInfo.processInfo.isOperatingSystemAtLeast(
      OperatingSystemVersion(majorVersion: 12, minorVersion: 0, patchVersion: 0)
    )
    let osVersionText =
      "macOS \(osVersion.majorVersion).\(osVersion.minorVersion).\(osVersion.patchVersion)"

    #if arch(arm64)
      let archSupported = true
    #else
      let archSupported = false
    #endif

    let available = availableDiskBytes()
    let required = (payload?.uncompressedBytes ?? 0) + 128 * 1024 * 1024
    let diskOK: Bool
    if payload == nil {
      diskOK = false
    } else if let available {
      diskOK = available >= required
    } else {
      diskOK = true
    }

    return Detection(
      archSupported: archSupported,
      osVersionText: osVersionText,
      osSupported: osSupported,
      diskAvailableBytes: available,
      diskRequiredBytes: required,
      diskOK: diskOK,
      payloadVersion: payload?.version,
      payloadUncompressedBytes: payload?.uncompressedBytes ?? 0,
      payloadError: payloadError,
      installed: installed,
      runningProcesses: running
    )
  }

  func installedInfo() -> InstalledInfo {
    let fm = FileManager.default
    let toolsExists = fm.fileExists(atPath: paths.toolsURL.path)
    var missing: [String] = []
    if toolsExists {
      for name in ["taix-shell", "taix-server", "taix-monitor-macos"] {
        let url = paths.toolsURL.appendingPathComponent(name)
        if !fm.isExecutableFile(atPath: url.path) {
          missing.append(name)
        }
      }
    }
    var version: String?
    if let text = try? String(contentsOf: paths.versionMarkerURL, encoding: .utf8) {
      let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
      if !trimmed.isEmpty { version = trimmed }
    }
    return InstalledInfo(toolsExists: toolsExists, missingBinaries: missing, version: version)
  }

  func loadSetupPreferences() -> SetupPreferences? {
    guard let data = try? Data(contentsOf: paths.setupPreferencesURL) else { return nil }
    return try? JSONDecoder().decode(SetupPreferences.self, from: data)
  }

  private func saveSetupPreferences(_ preferences: SetupPreferences) {
    let fm = FileManager.default
    try? fm.createDirectory(at: paths.appSupportDir, withIntermediateDirectories: true)
    if let data = try? JSONEncoder().encode(preferences) {
      try? data.write(to: paths.setupPreferencesURL, options: .atomic)
    }
  }

  private func availableDiskBytes() -> Int64? {
    let fm = FileManager.default
    var probe = paths.installRoot
    while !fm.fileExists(atPath: probe.path), probe.path != "/" {
      probe.deleteLastPathComponent()
    }
    guard
      let values = try? probe.resourceValues(forKeys: [.volumeAvailableCapacityForImportantUsageKey]
      ),
      let capacity = values.volumeAvailableCapacityForImportantUsage
    else {
      return nil
    }
    return capacity
  }

  func install(kind: InstallKind, options: InstallOptions, emit: @escaping (InstallerEvent) -> Void)
    async throws -> InstallOutcome
  {
    let info = try loadPayloadInfo()
    let logURL = paths.installerLogURL
    lastLogURL = logURL
    let writer = LogFileWriter(url: logURL)
    defer { writer.close() }

    func log(_ message: String) {
      writer.write(message)
      emit(.log(message))
    }

    log(
      L(
        "Taix 设置助手 v\(info.version) · \(kind.actionTitle)",
        "Taix Setup v\(info.version) · \(kind.actionTitle)"))
    log(L("安装位置：\(paths.installRoot.path)", "Install location: \(paths.installRoot.path)"))

    let tracker = StepTracker(
      titles: [
        L("停止运行中的 Taix", "Stop running Taix"),
        L("校验安装包", "Verify package"),
        L("解压安装包", "Extract package"),
        L("安装文件", "Install files"),
        L("配置开机启动", "Configure launch at login"),
        L("启动 Taix", "Launch Taix"),
      ],
      weights: [0.08, 0.05, 0.60, 0.12, 0.09, 0.06],
      emit: emit
    )

    var didReplaceTools = false
    do {
      try await runStep(tracker, 0) {
        try await self.stopProcesses(log: log)
      }

      var verifiedArchive: URL!
      try await runStep(tracker, 1) {
        self.tryEnsureInstallRoot()
        verifiedArchive = try self.verifyPayload(info: info, tracker: tracker, log: log)
      }

      let token = String(UUID().uuidString.prefix(8))
      let staging = paths.installRoot.appendingPathComponent(
        ".taix-install-\(getpid())-\(token)", isDirectory: true)
      setActiveStaging(staging)
      defer { removeStaging(staging) }

      try await runStep(tracker, 2) {
        try await self.extractPayload(
          archive: verifiedArchive, to: staging, info: info, tracker: tracker, log: log)
      }

      try await runStep(tracker, 3) {
        try self.installStagedFiles(staging: staging, version: info.version, log: log)
      }
      didReplaceTools = true

      try await runStep(tracker, 4) {
        try self.configureStartup(options: options, log: log)
      }

      let launched = try await runStep(tracker, 5) { () -> Bool in
        try await self.launchApp(options: options, log: log)
      }

      saveSetupPreferences(SetupPreferences(launchAtLogin: options.launchAtLogin))
      log(L("配置成功", "Setup succeeded"))
      return InstallOutcome(version: info.version, launched: launched, installedAt: paths.toolsURL)
    } catch {
      // 撤掉版本标记，避免后续启动被误判为已就绪而跳过修复
      if didReplaceTools {
        try? FileManager.default.removeItem(at: paths.versionMarkerURL)
      }
      let wrapped = wrapError(error)
      log(L("失败：\(wrapped.message)", "Failed: \(wrapped.message)"))
      throw wrapped
    }
  }

  private func runStep<T>(_ tracker: StepTracker, _ index: Int, _ body: () async throws -> T)
    async throws -> T
  {
    tracker.begin(index)
    do {
      let value = try await body()
      tracker.finish(index)
      return value
    } catch {
      tracker.fail(index)
      throw error
    }
  }

  private func tryEnsureInstallRoot() {
    let fm = FileManager.default
    if !fm.fileExists(atPath: paths.installRoot.path) {
      try? fm.createDirectory(at: paths.installRoot, withIntermediateDirectories: true)
    }
  }

  private func verifyPayload(info: PayloadInfo, tracker: StepTracker, log: (String) -> Void) throws
    -> URL
  {
    let fm = FileManager.default
    guard fm.isWritableFile(atPath: paths.installRoot.path) else {
      throw InstallerError(
        L(
          "没有写入 \(paths.installRoot.path) 的权限。请确认当前账户是管理员后重试。",
          "No permission to write to \(paths.installRoot.path). Make sure you are an administrator and try again."
        ))
    }

    let url = try archiveURL(for: info)
    let attrs = try? fm.attributesOfItem(atPath: url.path)
    let fileSize = (attrs?[.size] as? NSNumber)?.int64Value ?? info.compressedBytes
    if info.compressedBytes > 0, fileSize != info.compressedBytes {
      throw InstallerError(
        L(
          "安装包已损坏（大小不符），请重新下载。",
          "Installer payload is corrupted (size mismatch). Please download it again."))
    }

    log(L("正在校验安装包…", "Verifying installer payload…"))
    let handle = try FileHandle(forReadingFrom: url)
    defer { try? handle.close() }

    var hasher = SHA256()
    var readBytes: Int64 = 0
    let total = max(info.compressedBytes, 1)
    while true {
      let chunk = try handle.read(upToCount: 1024 * 1024) ?? Data()
      if chunk.isEmpty { break }
      hasher.update(data: chunk)
      readBytes += Int64(chunk.count)
      tracker.setFraction(Double(readBytes) / Double(total))
    }
    let digest = hasher.finalize().map { String(format: "%02x", $0) }.joined()
    guard digest.lowercased() == info.sha256.lowercased() else {
      throw InstallerError(
        L(
          "安装包校验失败，文件可能已损坏，请重新下载。",
          "Payload checksum mismatch. The download may be corrupted; please download it again."))
    }
    log(L("安装包校验通过", "Payload verified"))
    return url
  }

  private func extractPayload(
    archive: URL, to staging: URL, info: PayloadInfo, tracker: StepTracker, log: (String) -> Void
  ) async throws {
    let fm = FileManager.default
    do {
      try fm.createDirectory(at: staging, withIntermediateDirectories: true)
    } catch {
      throw InstallerError(
        L(
          "无法创建临时目录：\(error.localizedDescription)",
          "Could not create staging directory: \(error.localizedDescription)"))
    }

    log(L("正在解压安装包…", "Extracting payload…"))
    let state = ExtractionState()
    let archivePath = archive.path
    let stagingPath = staging.path

    Task.detached(priority: .userInitiated) {
      let result = Result {
        try Self.extractArchiveSync(archivePath: archivePath, destinationPath: stagingPath)
      }
      state.complete(result)
    }

    let totalBytes = max(info.uncompressedBytes, 1)
    while !state.isComplete {
      try? await Task.sleep(nanoseconds: 120_000_000)
      let extracted = Self.directorySize(staging)
      let fraction = min(0.98, Double(extracted) / Double(totalBytes))
      tracker.setFraction(fraction)
    }

    let result = state.finalResult()
    switch result {
    case .success:
      tracker.setFraction(1.0)
      log(L("解压完成", "Extraction complete"))
    case .failure(let error):
      log(L("解压错误：\(error)", "Extraction error: \(error)"))
      throw InstallerError(
        L(
          "解压安装包失败，安装包可能已损坏，请重新下载。",
          "Failed to extract the payload. The installer may be corrupted; please download it again."
        ))
    }
  }

  private static func extractArchiveSync(archivePath: String, destinationPath: String) throws {
    let fm = FileManager.default
    try fm.createDirectory(atPath: destinationPath, withIntermediateDirectories: true)

    guard
      let readStream = ArchiveByteStream.fileStream(
        path: FilePath(archivePath),
        mode: .readOnly,
        options: [],
        permissions: FilePermissions(rawValue: 0o644)
      )
    else {
      throw InstallerError(L("无法打开安装包", "Cannot open payload archive"))
    }
    defer { try? readStream.close() }

    guard let decompressionStream = ArchiveByteStream.decompressionStream(readingFrom: readStream)
    else {
      throw InstallerError(L("无法解压安装包", "Cannot decompress payload archive"))
    }
    defer { try? decompressionStream.close() }

    guard let decodeStream = ArchiveStream.decodeStream(readingFrom: decompressionStream) else {
      throw InstallerError(L("无法解析安装包", "Cannot decode payload archive"))
    }
    defer { try? decodeStream.close() }

    guard
      let extractStream = ArchiveStream.extractStream(
        extractingTo: FilePath(destinationPath),
        flags: [.ignoreOperationNotPermitted],
        threadCount: 0
      )
    else {
      throw InstallerError(L("无法写出安装文件", "Cannot create extract stream"))
    }
    defer { try? extractStream.close() }

    _ = try ArchiveStream.process(readingFrom: decodeStream, writingTo: extractStream)
  }

  private static func directorySize(_ url: URL) -> Int64 {
    let fm = FileManager.default
    guard
      let enumerator = fm.enumerator(
        at: url,
        includingPropertiesForKeys: [.fileSizeKey, .isRegularFileKey],
        options: [],
        errorHandler: { _, _ in true }
      )
    else { return 0 }
    var total: Int64 = 0
    for case let fileURL as URL in enumerator {
      guard let values = try? fileURL.resourceValues(forKeys: [.fileSizeKey, .isRegularFileKey]),
        values.isRegularFile == true,
        let size = values.fileSize
      else { continue }
      total += Int64(size)
    }
    return total
  }

  private func installStagedFiles(staging: URL, version: String, log: (String) -> Void) throws {
    let fm = FileManager.default
    let stagingTools = staging.appendingPathComponent("TaixTools", isDirectory: true)

    let required = ["taix-shell", "taix-server", "taix-monitor-macos"]
    for name in required {
      guard fm.fileExists(atPath: stagingTools.appendingPathComponent(name).path) else {
        throw InstallerError(
          L(
            "安装包内容不完整（缺少 TaixTools/\(name)），请重新下载。",
            "Payload is incomplete (missing TaixTools/\(name)). Please download it again."))
      }
    }

    // 供客户端判断后台组件是否就绪/需要更新
    do {
      try version.write(
        to: stagingTools.appendingPathComponent(".taix-version"), atomically: true, encoding: .utf8)
    } catch {
      throw InstallerError(
        L(
          "写入版本信息失败：\(error.localizedDescription)",
          "Failed to write version marker: \(error.localizedDescription)"))
    }

    ensureExecutablePermissions(in: stagingTools)
    let quarantined = stripQuarantine(in: stagingTools)
    if quarantined > 0 {
      log(L("已清理 \(quarantined) 个隔离属性", "Cleared quarantine flags on \(quarantined) items"))
    }

    cleanupStaleInstallDirs()

    let token = String(UUID().uuidString.prefix(8))
    let backup = paths.installRoot.appendingPathComponent(
      ".taix-backup-\(getpid())-\(token)", isDirectory: true)
    do {
      try fm.createDirectory(at: backup, withIntermediateDirectories: true)
    } catch {
      throw InstallerError(
        L(
          "无法在 \(paths.installRoot.path) 写入文件：\(error.localizedDescription)",
          "Cannot write to \(paths.installRoot.path): \(error.localizedDescription)"))
    }
    defer { try? fm.removeItem(at: backup) }

    var movedOldTools = false
    var placedNewTools = false
    let hadExisting = fm.fileExists(atPath: paths.toolsURL.path)

    do {
      if hadExisting {
        try fm.moveItem(at: paths.toolsURL, to: backup.appendingPathComponent("TaixTools"))
        movedOldTools = true
      }
      try fm.moveItem(at: stagingTools, to: paths.toolsURL)
      placedNewTools = true
      guard fm.fileExists(atPath: paths.toolsURL.appendingPathComponent("taix-shell").path) else {
        throw InstallerError(L("安装后校验失败", "Post-install verification failed"))
      }
    } catch {
      if placedNewTools { try? fm.removeItem(at: paths.toolsURL) }
      if movedOldTools {
        try? fm.moveItem(at: backup.appendingPathComponent("TaixTools"), to: paths.toolsURL)
      }
      if let installerError = error as? InstallerError {
        throw installerError
      }
      throw InstallerError(
        L(
          "安装后台组件失败：\(error.localizedDescription)",
          "Failed to install background tools: \(error.localizedDescription)"))
    }

    if hadExisting {
      log(L("已替换现有后台组件", "Replaced existing background tools"))
    } else {
      log(L("已写入 \(paths.toolsURL.path)", "Installed into \(paths.toolsURL.path)"))
    }
  }

  private func ensureExecutablePermissions(in tools: URL) {
    let fm = FileManager.default

    for name in ["taix-shell", "taix-server", "taix-monitor-macos"] {
      makeExecutable(tools.appendingPathComponent(name))
    }
    makeExecutable(tools.appendingPathComponent("TaixNotify.app/Contents/MacOS/TaixNotify"))

    if let plugins = try? fm.contentsOfDirectory(
      at: tools.appendingPathComponent("plugins"), includingPropertiesForKeys: nil)
    {
      for pluginDir in plugins {
        if let files = try? fm.contentsOfDirectory(at: pluginDir, includingPropertiesForKeys: nil) {
          for file in files where file.lastPathComponent.hasPrefix("taix-plugin-") {
            makeExecutable(file)
          }
        }
      }
    }
    if let files = try? fm.contentsOfDirectory(at: tools, includingPropertiesForKeys: nil) {
      for file in files where file.pathExtension == "sh" {
        makeExecutable(file)
      }
    }
  }

  private func makeExecutable(_ url: URL) {
    let fm = FileManager.default
    guard fm.fileExists(atPath: url.path) else { return }
    let attrs = try? fm.attributesOfItem(atPath: url.path)
    if let perms = (attrs?[.posixPermissions] as? NSNumber)?.uint16Value {
      let desired = perms | 0o111
      if desired != perms {
        try? fm.setAttributes([.posixPermissions: NSNumber(value: desired)], ofItemAtPath: url.path)
      }
    } else {
      try? fm.setAttributes([.posixPermissions: NSNumber(value: 0o755)], ofItemAtPath: url.path)
    }
  }

  @discardableResult
  private func stripQuarantine(in root: URL) -> Int {
    var removed = 0
    let fm = FileManager.default

    func strip(_ url: URL) {
      let path = url.path
      let result = path.withCString { removexattr($0, "com.apple.quarantine", 0) }
      if result == 0 { removed += 1 }
    }

    strip(root)
    if let enumerator = fm.enumerator(
      at: root, includingPropertiesForKeys: nil, options: [], errorHandler: { _, _ in true })
    {
      for case let url as URL in enumerator {
        strip(url)
      }
    }
    return removed
  }

  private func configureStartup(options: InstallOptions, log: (String) -> Void) throws {
    let agent = LaunchAgentManager(paths: paths, launchdEnabled: launchdEnabled)
    if options.launchAtLogin {
      do {
        try agent.install(toolsDir: paths.toolsURL, log: log)
      } catch let error as InstallerError {
        throw error
      } catch {
        throw InstallerError(
          L(
            "配置开机启动失败：\(error.localizedDescription)",
            "Failed to configure launch at login: \(error.localizedDescription)"))
      }
    } else {
      agent.uninstall(log: log)
    }
  }

  private func launchApp(options: InstallOptions, log: (String) -> Void) async throws -> Bool {
    guard options.launchAfterInstall else {
      log(L("已跳过自动打开 Taix", "Skipped opening Taix"))
      return false
    }

    // 注册了登录启动时由 LaunchAgent 拉起后台；未注册时由客户端启动时按需拉起本地后台
    if options.launchAtLogin {
      let serverReady = await waitForProcess(label: "taix-server", timeout: 3.0)
      if !serverReady {
        log(L("后台服务启动较慢，仍继续打开 Taix", "Background service is slow to start; opening Taix anyway"))
      }
    }

    let targetApp = HostApp.embeddedOuterAppURL ?? paths.appURL
    guard FileManager.default.fileExists(atPath: targetApp.path) else {
      log(L("已跳过打开 Taix（未找到 Taix.app）", "Skipped opening Taix (Taix.app not found)"))
      return false
    }
    let result = Shell.run("/usr/bin/open", [targetApp.path])
    if result.succeeded {
      log(L("已打开 Taix", "Opened Taix"))
      return true
    } else {
      log(
        L(
          "警告：无法自动打开 Taix：\(result.trimmedStderr)",
          "Warning: could not open Taix: \(result.trimmedStderr)"))
      return false
    }
  }

  private func waitForProcess(label: String, timeout: TimeInterval) async -> Bool {
    let deadline = Date().addingTimeInterval(timeout)
    while Date() < deadline {
      if ProcessScanner.runningLabels().contains(label) { return true }
      try? await Task.sleep(nanoseconds: 250_000_000)
    }
    return ProcessScanner.runningLabels().contains(label)
  }

  private func stopProcesses(log: (String) -> Void) async throws {
    if skipProcessStop {
      log(L("已跳过停止进程（测试模式）", "Skipped stopping processes (test mode)"))
      return
    }
    let agent = LaunchAgentManager(paths: paths, launchdEnabled: launchdEnabled)
    agent.bootout(log: log)

    var processes = ProcessScanner.runningProcesses()
    if processes.isEmpty {
      log(L("未检测到运行中的 Taix 进程", "No running Taix processes found"))
      return
    }

    let initialLabels = uniqueLabels(processes)
    log(
      L(
        "正在停止：\(initialLabels.joined(separator: "、"))",
        "Stopping: \(initialLabels.joined(separator: ", "))"))

    sendSignal(processes, SIGTERM)
    try? await Task.sleep(nanoseconds: 500_000_000)
    let deadline = Date().addingTimeInterval(4.0)
    while Date() < deadline {
      processes = ProcessScanner.runningProcesses()
      if processes.isEmpty { break }
      try? await Task.sleep(nanoseconds: 350_000_000)
    }

    processes = ProcessScanner.runningProcesses()
    if !processes.isEmpty {
      log(L("进程未退出，正在强制结束…", "Processes still running; forcing quit…"))
      sendSignal(processes, SIGKILL)
      let forceDeadline = Date().addingTimeInterval(2.5)
      while Date() < forceDeadline {
        processes = ProcessScanner.runningProcesses()
        if processes.isEmpty { break }
        try? await Task.sleep(nanoseconds: 300_000_000)
      }
    }

    let remaining = ProcessScanner.runningProcesses()
    if !remaining.isEmpty {
      let labels = uniqueLabels(remaining).joined(separator: L("、", ", "))
      throw InstallerError(
        L(
          "无法停止进程：\(labels)。请手动退出 Taix 后重试。",
          "Could not stop: \(labels). Please quit Taix manually and try again."
        ))
    }
    log(L("已停止运行中的 Taix 进程", "Stopped running Taix processes"))
  }

  private func sendSignal(_ processes: [RunningProcess], _ signal: Int32) {
    for process in processes {
      _ = kill(process.pid, signal)
    }
  }

  private func uniqueLabels(_ processes: [RunningProcess]) -> [String] {
    var seen = Set<String>()
    var labels: [String] = []
    for process in processes where seen.insert(process.label).inserted {
      labels.append(process.label)
    }
    return labels
  }

  func uninstall(deleteUserData: Bool, emit: @escaping (InstallerEvent) -> Void) async throws
    -> UninstallOutcome
  {
    let logURL = paths.installerLogURL
    lastLogURL = logURL
    let writer = LogFileWriter(url: logURL)
    defer { writer.close() }

    func log(_ message: String) {
      writer.write(message)
      emit(.log(message))
    }

    log(L("Taix 设置助手 · 卸载", "Taix Setup · Uninstall"))
    let tracker = StepTracker(
      titles: [
        L("停止运行中的 Taix", "Stop running Taix"),
        L("移除开机启动", "Remove launch at login"),
        L("删除后台组件", "Remove background tools"),
        L("清理残留文件", "Clean up leftovers"),
      ],
      weights: [0.20, 0.15, 0.35, 0.30],
      emit: emit
    )

    do {
      try await runStep(tracker, 0) {
        try await self.stopProcesses(log: log)
      }

      try await runStep(tracker, 1) {
        let agent = LaunchAgentManager(paths: self.paths, launchdEnabled: self.launchdEnabled)
        agent.uninstall(log: log)
      }

      try await runStep(tracker, 2) {
        try self.removeItemIfExists(self.paths.toolsURL, label: "TaixTools", log: log)
      }

      try await runStep(tracker, 3) {
        let fm = FileManager.default
        try? fm.removeItem(at: self.paths.cachesDir)
        try? fm.removeItem(atPath: self.paths.daemonSocketPath)
        try? fm.removeItem(atPath: self.paths.clientSocketPath)

        if deleteUserData {
          try self.removeItemIfExists(self.paths.appSupportDir, label: "用户数据", log: log)
          log(L("已删除用户数据", "Deleted user data"))
        } else {
          log(
            L(
              "已保留用户数据：\(self.paths.displayPath(self.paths.appSupportDir))",
              "Kept user data at \(self.paths.displayPath(self.paths.appSupportDir))"))
        }

        writer.close()
        try? fm.removeItem(at: self.paths.logsDir)
      }

      log(L("卸载完成", "Uninstall complete"))
      return UninstallOutcome(keptUserData: !deleteUserData)
    } catch {
      let wrapped = wrapError(error)
      log(L("失败：\(wrapped.message)", "Failed: \(wrapped.message)"))
      throw wrapped
    }
  }

  private func removeItemIfExists(_ url: URL, label: String, log: (String) -> Void) throws {
    let fm = FileManager.default
    guard fm.fileExists(atPath: url.path) else { return }
    do {
      try fm.removeItem(at: url)
      log(L("已删除 \(url.path)", "Removed \(url.path)"))
    } catch {
      throw InstallerError(
        L(
          "删除 \(url.path) 失败：\(error.localizedDescription)",
          "Failed to remove \(url.path): \(error.localizedDescription)"))
    }
  }

  private func setActiveStaging(_ url: URL) {
    stagingLock.lock()
    activeStagingURL = url
    stagingLock.unlock()
  }

  private func removeStaging(_ url: URL) {
    try? FileManager.default.removeItem(at: url)
    stagingLock.lock()
    if activeStagingURL == url { activeStagingURL = nil }
    stagingLock.unlock()
  }

  func cleanupTransient() {
    stagingLock.lock()
    let staging = activeStagingURL
    stagingLock.unlock()
    if let staging {
      try? FileManager.default.removeItem(at: staging)
    }
  }

  private func cleanupStaleInstallDirs() {
    let fm = FileManager.default
    guard
      let entries = try? fm.contentsOfDirectory(
        at: paths.installRoot, includingPropertiesForKeys: nil)
    else { return }
    let prefix = ".taix-install-"
    for entry in entries where entry.lastPathComponent.hasPrefix(prefix) {
      let remainder = String(entry.lastPathComponent.dropFirst(prefix.count))
      guard let pidText = remainder.split(separator: "-").first, let pid = Int32(pidText) else {
        continue
      }
      if pid == getpid() { continue }
      if kill(pid, 0) != 0 && errno == ESRCH {
        try? fm.removeItem(at: entry)
      }
    }
  }

  private func wrapError(_ error: Error) -> InstallerError {
    if let installerError = error as? InstallerError {
      return installerError
    }
    let nsError = error as NSError
    if nsError.domain == NSCocoaErrorDomain {
      switch nsError.code {
      case NSFileWriteNoPermissionError, NSFileReadNoPermissionError:
        return InstallerError(
          L(
            "没有权限访问安装位置，请确认当前账户是管理员后重试。",
            "Permission denied. Make sure you are an administrator and try again."))
      case NSFileWriteOutOfSpaceError:
        return InstallerError(
          L("磁盘空间不足，无法完成操作。", "Not enough disk space to complete the operation."))
      default:
        break
      }
    }
    return InstallerError(error.localizedDescription)
  }
}
