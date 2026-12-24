import Foundation

struct ProcessResult {
  let status: Int32
  let stdout: String
  let stderr: String

  var succeeded: Bool { status == 0 }
  var trimmedStderr: String { stderr.trimmingCharacters(in: .whitespacesAndNewlines) }
}

enum Shell {
  static func run(_ executable: String, _ arguments: [String], environment: [String: String]? = nil)
    -> ProcessResult
  {
    let process = Process()
    process.executableURL = URL(fileURLWithPath: executable)
    process.arguments = arguments
    if let environment {
      var env = ProcessInfo.processInfo.environment
      for (key, value) in environment {
        env[key] = value
      }
      process.environment = env
    }

    let outPipe = Pipe()
    let errPipe = Pipe()
    process.standardOutput = outPipe
    process.standardError = errPipe
    process.standardInput = FileHandle.nullDevice

    do {
      try process.run()
    } catch {
      return ProcessResult(status: -1, stdout: "", stderr: error.localizedDescription)
    }

    let outData = outPipe.fileHandleForReading.readDataToEndOfFile()
    let errData = errPipe.fileHandleForReading.readDataToEndOfFile()
    process.waitUntilExit()

    return ProcessResult(
      status: process.terminationStatus,
      stdout: String(decoding: outData, as: UTF8.self),
      stderr: String(decoding: errData, as: UTF8.self)
    )
  }
}

struct RunningProcess {
  let pid: Int32
  let label: String
}

enum ProcessScanner {
  static func runningProcesses() -> [RunningProcess] {
    let result = Shell.run("/bin/ps", ["-axww", "-o", "pid=,command="])
    guard result.succeeded else { return [] }
    let myPid = getpid()
    var found: [RunningProcess] = []

    for rawLine in result.stdout.split(separator: "\n", omittingEmptySubsequences: true) {
      let line = rawLine.trimmingCharacters(in: .whitespaces)
      guard let spaceIndex = line.firstIndex(where: { $0 == " " || $0 == "\t" }) else { continue }
      let pidText = line[..<spaceIndex]
      guard let pid = Int32(pidText), pid != myPid else { continue }
      let command = String(line[spaceIndex...]).trimmingCharacters(in: .whitespaces)
      guard let label = classify(command: command) else { continue }
      found.append(RunningProcess(pid: pid, label: label))
    }
    return found
  }

  static func classify(command: String) -> String? {
    // 用完整命令行匹配，避免安装路径/应用名带空格时取首 token 失败
    if command.contains("/Taix.app/Contents/MacOS/Taix") {
      return "Taix"
    }
    if command.contains("/TaixTools/plugins/") {
      return "taix-plugin"
    }

    guard
      let executable = command.split(whereSeparator: { $0 == " " || $0 == "\t" }).first.map(
        String.init)
    else {
      return nil
    }
    let name = (executable as NSString).lastPathComponent
    switch name {
    case "taix-shell", "taix-server", "taix-monitor-macos":
      return name
    case "TaixNotify":
      if command.contains("/TaixTools/") { return name }
      return nil
    default:
      return nil
    }
  }

  static func runningLabels() -> [String] {
    var seen = Set<String>()
    var labels: [String] = []
    for process in runningProcesses() {
      if seen.insert(process.label).inserted {
        labels.append(process.label)
      }
    }
    return labels
  }
}
