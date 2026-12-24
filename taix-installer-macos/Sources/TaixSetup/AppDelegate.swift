import AppKit
import SwiftUI

@MainActor
final class AppDelegate: NSObject, NSApplicationDelegate, NSWindowDelegate {
  private var window: NSWindow?
  private var viewModel: InstallerViewModel?

  nonisolated override init() {
    super.init()
  }

  func applicationDidFinishLaunching(_ notification: Notification) {
    let viewModel = InstallerViewModel()
    self.viewModel = viewModel

    let hostingView = NSHostingView(rootView: RootView(viewModel: viewModel))
    hostingView.frame = NSRect(x: 0, y: 0, width: 500, height: 380)

    let window = NSWindow(
      contentRect: NSRect(x: 0, y: 0, width: 500, height: 380),
      styleMask: [.titled, .closable, .miniaturizable, .fullSizeContentView],
      backing: .buffered,
      defer: false
    )
    window.title = L("Taix 设置助手", "Taix Setup")
    window.titleVisibility = .hidden
    window.titlebarAppearsTransparent = true
    window.isMovableByWindowBackground = true
    window.isOpaque = false
    window.backgroundColor = .clear
    window.contentMinSize = NSSize(width: 500, height: 380)
    window.contentMaxSize = NSSize(width: 500, height: 380)
    window.contentView = hostingView
    window.delegate = self
    window.isReleasedWhenClosed = false
    window.center()
    window.standardWindowButton(.zoomButton)?.isHidden = true

    self.window = window
    buildMenu()

    let mode: InstallerViewModel.LaunchMode
    let arguments = CommandLine.arguments
    if arguments.contains("--uninstall") {
      mode = .uninstallPrompt
    } else if arguments.contains("--auto") {
      mode = .autoUpdate
    } else {
      mode = .interactive
    }

    viewModel.start(mode: mode)
    window.makeKeyAndOrderFront(nil)
    NSApp.activate(ignoringOtherApps: true)
  }

  func windowShouldClose(_ sender: NSWindow) -> Bool {
    confirmTerminationIfBusy()
  }

  func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
    true
  }

  func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
    if viewModel?.isBusy == true {
      return confirmTerminationIfBusy() ? .terminateNow : .terminateCancel
    }
    return .terminateNow
  }

  func applicationWillTerminate(_ notification: Notification) {
    viewModel?.cleanupOnExit()
  }

  private func confirmTerminationIfBusy() -> Bool {
    guard let viewModel, viewModel.isBusy else { return true }
    let alert = NSAlert()
    alert.alertStyle = .warning
    alert.messageText = L("确认退出？", "Quit installer?")
    alert.informativeText = L(
      "正在进行的操作会被中断，确定要退出吗？",
      "The current operation will be interrupted. Are you sure you want to quit?"
    )
    alert.addButton(withTitle: L("继续操作", "Keep Running"))
    let quitButton = alert.addButton(withTitle: L("退出", "Quit"))
    if #available(macOS 11.0, *) {
      quitButton.hasDestructiveAction = true
    }
    return alert.runModal() == .alertSecondButtonReturn
  }

  private func buildMenu() {
    let appName = L("Taix 设置助手", "Taix Setup")
    let mainMenu = NSMenu()

    let appMenuItem = NSMenuItem()
    mainMenu.addItem(appMenuItem)
    let appMenu = NSMenu()
    appMenu.addItem(
      withTitle: L("关于 \(appName)", "About \(appName)"),
      action: #selector(NSApplication.orderFrontStandardAboutPanel(_:)),
      keyEquivalent: ""
    )
    appMenu.addItem(.separator())
    appMenu.addItem(
      withTitle: L("隐藏 \(appName)", "Hide \(appName)"),
      action: #selector(NSApplication.hide(_:)),
      keyEquivalent: "h"
    )
    let hideOthers = appMenu.addItem(
      withTitle: L("隐藏其他", "Hide Others"),
      action: #selector(NSApplication.hideOtherApplications(_:)),
      keyEquivalent: "h"
    )
    hideOthers.keyEquivalentModifierMask = [.command, .option]
    appMenu.addItem(
      withTitle: L("显示全部", "Show All"),
      action: #selector(NSApplication.unhideAllApplications(_:)),
      keyEquivalent: ""
    )
    appMenu.addItem(.separator())
    appMenu.addItem(
      withTitle: L("退出 \(appName)", "Quit \(appName)"),
      action: #selector(NSApplication.terminate(_:)),
      keyEquivalent: "q"
    )
    appMenuItem.submenu = appMenu

    let editMenuItem = NSMenuItem()
    mainMenu.addItem(editMenuItem)
    let editMenu = NSMenu(title: L("编辑", "Edit"))
    editMenu.addItem(
      withTitle: L("拷贝", "Copy"), action: #selector(NSText.copy(_:)), keyEquivalent: "c")
    editMenu.addItem(
      withTitle: L("全选", "Select All"), action: #selector(NSText.selectAll(_:)), keyEquivalent: "a")
    editMenuItem.submenu = editMenu

    let windowMenuItem = NSMenuItem()
    mainMenu.addItem(windowMenuItem)
    let windowMenu = NSMenu(title: L("窗口", "Window"))
    windowMenu.addItem(
      withTitle: L("最小化", "Minimize"),
      action: #selector(NSWindow.performMiniaturize(_:)),
      keyEquivalent: "m"
    )
    windowMenu.addItem(
      withTitle: L("关闭", "Close"),
      action: #selector(NSWindow.performClose(_:)),
      keyEquivalent: "w"
    )
    windowMenuItem.submenu = windowMenu

    NSApp.mainMenu = mainMenu
    NSApp.windowsMenu = windowMenu
  }
}
