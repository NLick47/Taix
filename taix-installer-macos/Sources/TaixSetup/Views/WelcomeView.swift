import AppKit
import SwiftUI

struct WelcomeView: View {
  @ObservedObject var viewModel: InstallerViewModel

  var body: some View {
    if let detection = viewModel.detection {
      if let problem = environmentProblem(detection) {
        UnsupportedContentView(message: problem, onQuit: { viewModel.terminateInstaller() })
      } else if detection.installed.anythingInstalled {
        InstalledContentView(viewModel: viewModel, detection: detection)
      } else {
        FreshContentView(viewModel: viewModel)
      }
    } else {
      Spacer()
    }
  }

  private func environmentProblem(_ detection: Detection) -> String? {
    if let error = detection.payloadError {
      return error
    }
    if !detection.archSupported {
      return L("Taix 需要 Apple 芯片（arm64）的 Mac。", "Taix requires a Mac with Apple silicon (arm64).")
    }
    if !detection.osSupported {
      return L("Taix 需要 macOS 12 或更高版本。", "Taix requires macOS 12 or later.")
    }
    if !detection.diskOK {
      return L(
        "磁盘空间不足，无法启用后台组件。", "There is not enough free disk space to enable the background tools.")
    }
    return nil
  }
}

private struct FreshContentView: View {
  @ObservedObject var viewModel: InstallerViewModel

  var body: some View {
    VStack(spacing: 0) {
      Image(nsImage: NSApp.applicationIconImage)
        .resizable()
        .interpolation(.high)
        .frame(width: 84, height: 84)

      Text(L("欢迎使用 Taix", "Welcome to Taix"))
        .font(.system(size: 21, weight: .semibold))
        .padding(.top, 14)

      Text(
        L(
          "启用后台组件后，Taix 即可在后台统计应用与网站使用时长。",
          "Enable the background tools so Taix can track app and website usage in the background.")
      )
      .font(.system(size: 13))
      .foregroundColor(.secondary)
      .multilineTextAlignment(.center)
      .fixedSize(horizontal: false, vertical: true)
      .frame(maxWidth: 340)
      .padding(.top, 6)

      OptionToggleCard(
        title: L("登录时自动启动", "Launch at login"),
        subtitle: L("随系统启动在后台运行，无需手动打开", "Run in the background automatically when you log in"),
        isOn: $viewModel.options.launchAtLogin
      )
      .padding(.top, 20)

      Spacer(minLength: 14)

      Button(L("启用", "Enable")) {
        viewModel.startInteractiveInstall(kind: .fresh)
      }
      .buttonStyle(.borderedProminent)
      .controlSize(.large)
      .keyboardShortcut(.defaultAction)
      .frame(width: 220)
    }
  }
}

private struct InstalledContentView: View {
  @ObservedObject var viewModel: InstallerViewModel
  let detection: Detection

  private var installedVersion: String { detection.installed.version ?? "?" }
  private var bundledVersion: String { detection.payloadVersion ?? "?" }

  private var versionComparison: Int {
    guard let installed = detection.installed.version, detection.payloadVersion != nil else {
      return 0
    }
    return compareVersions(installed, bundledVersion)
  }

  private var primaryKind: InstallKind {
    if detection.installed.isComplete, versionComparison < 0 { return .update }
    return .repair
  }

  private var primaryTitle: String {
    if primaryKind == .update {
      return L("更新到 v\(bundledVersion)", "Update to v\(bundledVersion)")
    }
    return detection.installed.isComplete ? L("修复", "Repair") : L("修复安装", "Repair")
  }

  private var summary: String {
    if !detection.installed.isComplete {
      return L("后台组件不完整，修复后会重新写入。", "The background tools are incomplete and can be repaired.")
    }
    if versionComparison < 0 {
      return L(
        "发现新版本 v\(bundledVersion)（当前 v\(installedVersion)）。",
        "Version v\(bundledVersion) is available (currently v\(installedVersion)).")
    }
    if versionComparison > 0 {
      return L(
        "当前后台组件 v\(installedVersion) 比安装包 v\(bundledVersion) 更新。",
        "Installed tools v\(installedVersion) are newer than package v\(bundledVersion).")
    }
    return L(
      "后台组件 v\(installedVersion) 已是最新版本。", "Background tools v\(installedVersion) are up to date.")
  }

  var body: some View {
    VStack(spacing: 0) {
      Image(nsImage: NSApp.applicationIconImage)
        .resizable()
        .interpolation(.high)
        .frame(width: 76, height: 76)

      Text(L("Taix 后台组件", "Taix Background Tools"))
        .font(.system(size: 21, weight: .semibold))
        .padding(.top, 14)

      Text(summary)
        .font(.system(size: 13))
        .foregroundColor(.secondary)
        .multilineTextAlignment(.center)
        .fixedSize(horizontal: false, vertical: true)
        .frame(maxWidth: 340)
        .padding(.top, 6)

      Spacer(minLength: 16)

      HStack(spacing: 10) {
        Button(L("卸载…", "Uninstall…")) {
          viewModel.requestUninstall()
        }
        .buttonStyle(.bordered)
        .controlSize(.large)

        Spacer()

        Button(primaryTitle) {
          viewModel.startInteractiveInstall(kind: primaryKind)
        }
        .buttonStyle(.borderedProminent)
        .controlSize(.large)
        .keyboardShortcut(.defaultAction)
        .disabled(!detection.canInstall)
      }
      .frame(maxWidth: 360)
    }
  }
}

private struct UnsupportedContentView: View {
  let message: String
  let onQuit: () -> Void

  var body: some View {
    VStack(spacing: 0) {
      Spacer()
      Image(systemName: "exclamationmark.triangle.fill")
        .font(.system(size: 36))
        .foregroundColor(.orange)
      Text(L("无法启用 Taix", "Unable to Set Up Taix"))
        .font(.system(size: 20, weight: .semibold))
        .padding(.top, 14)
      Text(message)
        .font(.system(size: 13))
        .foregroundColor(.secondary)
        .multilineTextAlignment(.center)
        .fixedSize(horizontal: false, vertical: true)
        .frame(maxWidth: 340)
        .padding(.top, 6)
      Spacer()
      Button(L("退出", "Quit")) {
        onQuit()
      }
      .buttonStyle(.bordered)
      .controlSize(.large)
      .keyboardShortcut(.defaultAction)
    }
  }
}
