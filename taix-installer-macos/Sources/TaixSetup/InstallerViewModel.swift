import AppKit
import Combine
import Foundation

@MainActor
final class InstallerViewModel: ObservableObject {
  enum Phase: Equatable {
    case checking
    case welcome
    case uninstallConfirm
    case running(Operation)
    case finished(Operation)
    case failed(Operation, String)
  }

  enum LaunchMode {
    case interactive
    case autoUpdate
    case uninstallPrompt
  }

  @Published var phase: Phase = .checking
  @Published var detection: Detection?
  @Published var options = InstallOptions()
  @Published var steps: [ServiceStep] = []
  @Published var progress: Double = 0
  @Published var isBusy: Bool = false
  @Published var launchedAfterInstall: Bool = false
  @Published var keptUserData: Bool = true
  @Published var outerAppTrashError: String?

  let paths: AppPaths
  let service: InstallerService

  private var lastOperation: Operation?
  private var lastInstallOptions = InstallOptions()
  private var lastUninstallDeleteData = false
  private var uninstallPromptFromLaunch = false

  init() {
    self.paths = .default
    self.service = InstallerService()
  }

  func start(mode: LaunchMode = .interactive) {
    guard detection == nil else { return }
    refreshDetection()

    switch mode {
    case .interactive:
      options = InstallOptions()
      phase = .welcome
    case .uninstallPrompt:
      uninstallPromptFromLaunch = true
      phase = .uninstallConfirm
    case .autoUpdate:
      guard let detection, detection.installed.anythingInstalled, detection.canInstall else {
        phase = .welcome
        return
      }
      var opts = InstallOptions()
      opts.launchAtLogin = service.loadSetupPreferences()?.launchAtLogin ?? true
      opts.launchAfterInstall = true
      let installed = detection.installed.version ?? ""
      let bundled = detection.payloadVersion ?? ""
      let kind: InstallKind = compareVersions(installed, bundled) < 0 ? .update : .repair
      beginInstall(kind: kind, options: opts)
    }
  }

  func refreshDetection() {
    detection = service.detect()
  }

  func cleanupOnExit() {
    service.cleanupTransient()
  }

  func startInteractiveInstall(kind: InstallKind) {
    var opts = options
    opts.launchAfterInstall = true
    beginInstall(kind: kind, options: opts)
  }

  private func beginInstall(kind: InstallKind, options: InstallOptions) {
    let operation = Operation.install(kind)
    lastOperation = operation
    lastInstallOptions = options
    self.options = options
    resetRunState()
    isBusy = true
    phase = .running(operation)

    let service = self.service
    let emit = makeEmit()
    Task {
      do {
        let outcome = try await service.install(kind: kind, options: options, emit: emit)
        self.launchedAfterInstall = outcome.launched
        self.finishOperation(operation: operation)
      } catch {
        self.failOperation(operation: operation, error: error)
      }
    }
  }

  func requestUninstall() {
    uninstallPromptFromLaunch = false
    phase = .uninstallConfirm
  }

  func cancelUninstall() {
    if uninstallPromptFromLaunch {
      NSApp.terminate(nil)
    } else {
      phase = .welcome
    }
  }

  func confirmUninstall(deleteUserData: Bool) {
    let operation = Operation.uninstall
    lastOperation = operation
    lastUninstallDeleteData = deleteUserData
    outerAppTrashError = nil
    resetRunState()
    isBusy = true
    phase = .running(operation)

    let service = self.service
    let emit = makeEmit()
    Task {
      do {
        let outcome = try await service.uninstall(deleteUserData: deleteUserData, emit: emit)
        self.keptUserData = outcome.keptUserData
        self.finishOperation(operation: operation)
      } catch {
        self.failOperation(operation: operation, error: error)
      }
    }
  }

  func retryLastOperation() {
    guard let operation = lastOperation else {
      phase = .welcome
      return
    }
    switch operation {
    case .install(let kind):
      beginInstall(kind: kind, options: lastInstallOptions)
    case .uninstall:
      confirmUninstall(deleteUserData: lastUninstallDeleteData)
    }
  }

  private func resetRunState() {
    steps = []
    progress = 0
  }

  private func finishOperation(operation: Operation) {
    isBusy = false
    refreshDetection()
    phase = .finished(operation)

    // 已打开 Taix 时助手自动退出，把前台留给客户端
    if case .install = operation, launchedAfterInstall {
      DispatchQueue.main.asyncAfter(deadline: .now() + 0.6) {
        NSApp.terminate(nil)
      }
    }
  }

  private func failOperation(operation: Operation, error: Error) {
    isBusy = false
    refreshDetection()
    let message = (error as? InstallerError)?.message ?? error.localizedDescription
    phase = .failed(operation, message)
  }

  private func makeEmit() -> (InstallerEvent) -> Void {
    return { [weak self] event in
      Task { @MainActor in
        self?.apply(event)
      }
    }
  }

  private func apply(_ event: InstallerEvent) {
    switch event {
    case .steps(let steps):
      self.steps = steps
    case .progress(let value):
      self.progress = value
    case .log:
      break
    }
  }

  var failedLogURL: URL {
    service.lastLogURL ?? paths.installerLogURL
  }

  private var outerAppURL: URL {
    HostApp.embeddedOuterAppURL ?? paths.appURL
  }

  var hasOuterApp: Bool {
    FileManager.default.fileExists(atPath: outerAppURL.path)
  }

  var hasOuterAppToTrash: Bool {
    guard let outer = HostApp.embeddedOuterAppURL else { return false }
    return FileManager.default.fileExists(atPath: outer.path)
  }

  private func openTaix() {
    let appURL = outerAppURL
    guard FileManager.default.fileExists(atPath: appURL.path) else { return }
    let configuration = NSWorkspace.OpenConfiguration()
    NSWorkspace.shared.openApplication(at: appURL, configuration: configuration) { _, _ in }
  }

  func openTaixAndFinish() {
    openTaix()
    DispatchQueue.main.asyncAfter(deadline: .now() + 0.35) {
      NSApp.terminate(nil)
    }
  }

  func terminateInstaller() {
    NSApp.terminate(nil)
  }

  func finishUninstallAndQuit() {
    if let outer = HostApp.embeddedOuterAppURL, FileManager.default.fileExists(atPath: outer.path) {
      do {
        try FileManager.default.trashItem(at: outer, resultingItemURL: nil)
      } catch {
        outerAppTrashError = L(
          "无法将 Taix.app 移到废纸篓：\(error.localizedDescription)。请手动将其拖到废纸篓。",
          "Could not move Taix.app to the Trash: \(error.localizedDescription). Please drag it to the Trash manually."
        )
        return
      }
    }
    NSApp.terminate(nil)
  }
}
