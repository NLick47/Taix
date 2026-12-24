import SwiftUI

struct UninstallConfirmView: View {
  @ObservedObject var viewModel: InstallerViewModel
  @State private var deleteUserData = false

  var body: some View {
    VStack(spacing: 0) {
      Image(systemName: "trash")
        .font(.system(size: 34, weight: .regular))
        .foregroundColor(.red)

      Text(L("卸载 Taix？", "Uninstall Taix?"))
        .font(.system(size: 21, weight: .semibold))
        .padding(.top, 14)

      Text(
        L(
          "将移除后台组件、登录启动项与缓存，并把 Taix.app 移到废纸篓。",
          "This removes the background tools, launch at login item and caches, and moves Taix.app to the Trash."
        )
      )
      .font(.system(size: 13))
      .foregroundColor(.secondary)
      .multilineTextAlignment(.center)
      .fixedSize(horizontal: false, vertical: true)
      .frame(maxWidth: 340)
      .padding(.top, 6)

      OptionToggleCard(
        title: L("同时删除用户数据", "Also delete user data"),
        subtitle: L(
          "统计数据库与设置（~/Library/Application Support/Taix）", "Statistics database and settings"),
        isOn: $deleteUserData
      )
      .padding(.top, 20)

      Spacer(minLength: 14)

      HStack(spacing: 10) {
        Button(L("取消", "Cancel")) {
          viewModel.cancelUninstall()
        }
        .buttonStyle(.bordered)
        .controlSize(.large)
        .keyboardShortcut(.cancelAction)

        Button(L("卸载", "Uninstall"), role: .destructive) {
          viewModel.confirmUninstall(deleteUserData: deleteUserData)
        }
        .buttonStyle(.borderedProminent)
        .tint(.red)
        .controlSize(.large)
        .keyboardShortcut(.defaultAction)
      }
    }
  }
}
