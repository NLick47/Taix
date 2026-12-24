import AppKit
import SwiftUI

struct ProgressPaneView: View {
  @ObservedObject var viewModel: InstallerViewModel
  let operation: Operation

  private var title: String {
    switch operation {
    case .install(let kind):
      return kind.runningTitle
    case .uninstall:
      return L("正在卸载…", "Uninstalling…")
    }
  }

  private var activeTitle: String {
    if let active = viewModel.steps.first(where: { $0.state == .running })
      ?? viewModel.steps.first(where: { $0.state == .failed })
    {
      return active.title
    }
    return ""
  }

  private var clampedProgress: Double {
    min(max(viewModel.progress, 0), 1)
  }

  var body: some View {
    VStack(spacing: 0) {
      Spacer()

      Image(nsImage: NSApp.applicationIconImage)
        .resizable()
        .interpolation(.high)
        .frame(width: 68, height: 68)

      Text(title)
        .font(.system(size: 20, weight: .semibold))
        .padding(.top, 16)

      Text(activeTitle)
        .font(.system(size: 12))
        .foregroundColor(.secondary)
        .padding(.top, 5)

      ProgressView(value: clampedProgress)
        .progressViewStyle(.linear)
        .frame(width: 260)
        .padding(.top, 18)

      Spacer()
    }
    .frame(maxWidth: .infinity, maxHeight: .infinity)
  }
}

struct DoneView: View {
  @ObservedObject var viewModel: InstallerViewModel
  let operation: Operation

  var body: some View {
    VStack(spacing: 0) {
      Spacer()

      Image(systemName: "checkmark.circle.fill")
        .font(.system(size: 44))
        .foregroundColor(.green)

      Text(title)
        .font(.system(size: 21, weight: .semibold))
        .padding(.top, 14)

      VStack(spacing: 4) {
        ForEach(subtitleLines, id: \.self) { line in
          Text(line)
            .font(.system(size: 13))
            .foregroundColor(.secondary)
            .multilineTextAlignment(.center)
            .fixedSize(horizontal: false, vertical: true)
        }
        if !operation.isInstall, let error = viewModel.outerAppTrashError {
          Text(error)
            .font(.system(size: 11))
            .foregroundColor(.red)
            .multilineTextAlignment(.center)
            .fixedSize(horizontal: false, vertical: true)
            .padding(.top, 4)
        }
      }
      .frame(maxWidth: 360)
      .padding(.top, 6)

      Spacer()

      primaryButton
        .buttonStyle(.borderedProminent)
        .controlSize(.large)
        .keyboardShortcut(.defaultAction)
        .frame(width: 220)
    }
  }

  private var title: String {
    switch operation {
    case .install(let kind):
      return kind.doneTitle
    case .uninstall:
      return L("卸载完成", "Uninstall Complete")
    }
  }

  private var subtitleLines: [String] {
    switch operation {
    case .install:
      if viewModel.launchedAfterInstall {
        return [L("后台组件已就绪，Taix 已打开。", "Background tools are ready and Taix has been opened.")]
      }
      return [
        L(
          "后台组件已就绪，点击下方按钮开始使用 Taix。", "Background tools are ready. Click below to start using Taix."
        )
      ]
    case .uninstall:
      var lines = [L("后台组件已从本机移除。", "Background tools were removed from this Mac.")]
      if viewModel.keptUserData {
        lines.append(L("已保留用户数据。", "Your user data was kept."))
      } else {
        lines.append(L("用户数据已删除。", "User data was deleted."))
      }
      if viewModel.hasOuterAppToTrash {
        lines.append(
          L("点击下方按钮将 Taix.app 移到废纸篓并退出。", "Click below to move Taix.app to the Trash and quit."))
      }
      return lines
    }
  }

  @ViewBuilder
  private var primaryButton: some View {
    if operation.isInstall {
      if viewModel.launchedAfterInstall {
        Button(L("完成", "Done")) {
          viewModel.terminateInstaller()
        }
      } else if viewModel.hasOuterApp {
        Button(L("开始使用 Taix", "Start Using Taix")) {
          viewModel.openTaixAndFinish()
        }
      } else {
        Button(L("完成", "Done")) {
          viewModel.terminateInstaller()
        }
      }
    } else {
      Button(
        viewModel.hasOuterAppToTrash ? L("移到废纸篓并退出", "Move to Trash & Quit") : L("关闭", "Close")
      ) {
        if viewModel.hasOuterAppToTrash {
          viewModel.finishUninstallAndQuit()
        } else {
          viewModel.terminateInstaller()
        }
      }
    }
  }
}

struct FailedView: View {
  @ObservedObject var viewModel: InstallerViewModel
  let operation: Operation
  let message: String

  private var title: String {
    switch operation {
    case .install(.fresh):
      return L("启用失败", "Setup Failed")
    case .install(.update):
      return L("更新失败", "Update Failed")
    case .install(.repair):
      return L("修复失败", "Repair Failed")
    case .uninstall:
      return L("卸载失败", "Uninstall Failed")
    }
  }

  var body: some View {
    VStack(spacing: 0) {
      Spacer()

      Image(systemName: "exclamationmark.triangle.fill")
        .font(.system(size: 40))
        .foregroundColor(.orange)

      Text(title)
        .font(.system(size: 21, weight: .semibold))
        .padding(.top, 14)

      Text(message)
        .font(.system(size: 13))
        .foregroundColor(.secondary)
        .multilineTextAlignment(.center)
        .fixedSize(horizontal: false, vertical: true)
        .frame(maxWidth: 360)
        .padding(.top, 6)

      Text(
        L(
          "日志：\(viewModel.paths.displayPath(viewModel.failedLogURL))",
          "Log: \(viewModel.paths.displayPath(viewModel.failedLogURL))")
      )
      .font(.system(size: 10, design: .monospaced))
      .foregroundColor(.secondary.opacity(0.8))
      .textSelection(.enabled)
      .padding(.top, 8)

      Spacer()

      HStack(spacing: 10) {
        Button(L("退出", "Quit")) {
          viewModel.terminateInstaller()
        }
        .buttonStyle(.bordered)
        .controlSize(.large)

        Button(L("重试", "Retry")) {
          viewModel.retryLastOperation()
        }
        .buttonStyle(.borderedProminent)
        .controlSize(.large)
        .keyboardShortcut(.defaultAction)
      }
      .frame(maxWidth: 260)
    }
  }
}
