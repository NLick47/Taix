import SwiftUI

struct RootView: View {
  @ObservedObject var viewModel: InstallerViewModel

  var body: some View {
    ZStack {
      VisualEffectView(material: .windowBackground, blendingMode: .behindWindow)
      content
        .padding(.horizontal, 36)
        .padding(.top, 44)
        .padding(.bottom, 28)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
    .frame(width: 500, height: 380)
    .ignoresSafeArea()
  }

  @ViewBuilder
  private var content: some View {
    switch viewModel.phase {
    case .checking:
      CheckingView()
    case .welcome:
      WelcomeView(viewModel: viewModel)
    case .uninstallConfirm:
      UninstallConfirmView(viewModel: viewModel)
    case .running(let operation):
      ProgressPaneView(viewModel: viewModel, operation: operation)
    case .finished(let operation):
      DoneView(viewModel: viewModel, operation: operation)
    case .failed(let operation, let message):
      FailedView(viewModel: viewModel, operation: operation, message: message)
    }
  }
}

private struct CheckingView: View {
  var body: some View {
    ProgressView()
      .controlSize(.small)
  }
}
