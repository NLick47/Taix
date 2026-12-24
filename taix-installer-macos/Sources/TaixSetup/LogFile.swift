import Foundation

final class LogFileWriter {
  let url: URL
  private var handle: FileHandle?
  private let lock = NSLock()
  private let formatter: DateFormatter

  init(url: URL) {
    self.url = url
    let fm = FileManager.default
    try? fm.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
    fm.createFile(atPath: url.path, contents: nil)
    handle = try? FileHandle(forWritingTo: url)
    let formatter = DateFormatter()
    formatter.locale = Locale(identifier: "en_US_POSIX")
    formatter.dateFormat = "HH:mm:ss"
    self.formatter = formatter
  }

  func write(_ line: String, timestamped: Bool = true) {
    lock.lock()
    defer { lock.unlock() }
    guard let handle else { return }
    let prefix = timestamped ? "[\(formatter.string(from: Date()))] " : ""
    let text = prefix + line + "\n"
    if let data = text.data(using: .utf8) {
      handle.write(data)
    }
  }

  func close() {
    lock.lock()
    defer { lock.unlock() }
    try? handle?.close()
    handle = nil
  }

  deinit {
    close()
  }
}
