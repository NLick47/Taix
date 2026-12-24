import Foundation

enum L10n {
  static let isChinese: Bool = {
    let preferred = Locale.preferredLanguages.first ?? Locale.current.identifier
    return preferred.lowercased().hasPrefix("zh")
  }()
}

func L(_ zh: String, _ en: String) -> String {
  L10n.isChinese ? zh : en
}

struct InstallerError: LocalizedError {
  let message: String

  init(_ message: String) {
    self.message = message
  }

  var errorDescription: String? { message }
}

struct InstalledInfo: Equatable {
  var toolsExists: Bool
  var missingBinaries: [String]
  var version: String?

  var isComplete: Bool { toolsExists && missingBinaries.isEmpty && version != nil }
  var anythingInstalled: Bool { toolsExists }
}

struct Detection {
  var archSupported: Bool
  var osVersionText: String
  var osSupported: Bool
  var diskAvailableBytes: Int64?
  var diskRequiredBytes: Int64
  var diskOK: Bool
  var payloadVersion: String?
  var payloadUncompressedBytes: Int64
  var payloadError: String?
  var installed: InstalledInfo
  var runningProcesses: [String]

  var canInstall: Bool {
    archSupported && osSupported && diskOK && payloadError == nil && payloadVersion != nil
  }
}

struct InstallOptions: Equatable {
  var launchAtLogin: Bool = true
  var launchAfterInstall: Bool = true
}

enum InstallKind: Equatable {
  case fresh
  case update
  case repair

  var actionTitle: String {
    switch self {
    case .fresh: return L("启用", "Enable")
    case .update: return L("更新", "Update")
    case .repair: return L("修复", "Repair")
    }
  }

  var runningTitle: String {
    switch self {
    case .fresh: return L("正在配置…", "Setting up…")
    case .update: return L("正在更新…", "Updating…")
    case .repair: return L("正在修复…", "Repairing…")
    }
  }

  var doneTitle: String {
    switch self {
    case .fresh: return L("准备就绪", "You're All Set")
    case .update: return L("更新完成", "Update Complete")
    case .repair: return L("修复完成", "Repair Complete")
    }
  }
}

enum Operation: Equatable {
  case install(InstallKind)
  case uninstall

  var isInstall: Bool {
    if case .install = self { return true }
    return false
  }
}

enum StepState: Equatable {
  case pending
  case running
  case done
  case failed
}

struct ServiceStep: Equatable {
  var title: String
  var state: StepState
}

enum InstallerEvent {
  case steps([ServiceStep])
  case progress(Double)
  case log(String)
}

struct InstallOutcome {
  let version: String
  let launched: Bool
  let installedAt: URL
}

struct UninstallOutcome {
  let keptUserData: Bool
}

struct PayloadInfo: Codable {
  let version: String
  let archive: String
  let compression: String
  let compressedBytes: Int64
  let uncompressedBytes: Int64
  let sha256: String
}

struct SetupPreferences: Codable {
  var launchAtLogin: Bool
}

func parseVersionComponents(_ version: String) -> [Int] {
  let trimmed = version.trimmingCharacters(in: .whitespacesAndNewlines)
    .replacingOccurrences(of: "^[vV]", with: "", options: .regularExpression)
  let core =
    trimmed.split(separator: "-", maxSplits: 1, omittingEmptySubsequences: true).first ?? ""
  return core.split(separator: ".").map { part in
    let digits = part.prefix { $0.isNumber }
    return Int(digits) ?? 0
  }
}

func compareVersions(_ lhs: String, _ rhs: String) -> Int {
  let a = parseVersionComponents(lhs)
  let b = parseVersionComponents(rhs)
  let count = max(a.count, b.count)
  for index in 0..<count {
    let av = index < a.count ? a[index] : 0
    let bv = index < b.count ? b[index] : 0
    if av != bv { return av < bv ? -1 : 1 }
  }
  return 0
}
