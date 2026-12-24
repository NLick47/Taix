import Foundation

final class StepTracker {
  private let emit: (InstallerEvent) -> Void
  private let weights: [Double]
  private let totalWeight: Double
  private(set) var steps: [ServiceStep]
  private var currentIndex: Int = 0
  private var currentFraction: Double = 0
  private var lastProgress: Double = -1

  init(titles: [String], weights: [Double], emit: @escaping (InstallerEvent) -> Void) {
    self.emit = emit
    self.weights = weights
    self.totalWeight = max(weights.reduce(0, +), 0.0001)
    self.steps = titles.map { ServiceStep(title: $0, state: .pending) }
    emit(.steps(steps))
    emit(.progress(0))
  }

  func begin(_ index: Int) {
    guard index >= 0, index < steps.count else { return }
    currentIndex = index
    currentFraction = 0
    steps[index].state = .running
    emit(.steps(steps))
    emitProgress(force: true)
  }

  func setFraction(_ fraction: Double) {
    currentFraction = min(max(fraction, 0), 1)
    emitProgress(force: false)
  }

  func finish(_ index: Int) {
    guard index >= 0, index < steps.count else { return }
    steps[index].state = .done
    currentFraction = 1
    emit(.steps(steps))
    emitProgress(force: true)
  }

  func fail(_ index: Int) {
    guard index >= 0, index < steps.count else { return }
    steps[index].state = .failed
    emit(.steps(steps))
  }

  private func emitProgress(force: Bool) {
    let prefix = weights.prefix(currentIndex).reduce(0, +)
    let weight = currentIndex < weights.count ? weights[currentIndex] : 0
    let overall = min(max((prefix + weight * currentFraction) / totalWeight, 0), 1)
    if force || overall - lastProgress >= 0.008 || overall >= 0.999 {
      lastProgress = overall
      emit(.progress(overall))
    }
  }
}

final class ExtractionState {
  private let lock = NSLock()
  private var result: Result<Void, Error>?

  func complete(_ result: Result<Void, Error>) {
    lock.lock()
    self.result = result
    lock.unlock()
  }

  var isComplete: Bool {
    lock.lock()
    defer { lock.unlock() }
    return result != nil
  }

  func finalResult() -> Result<Void, Error> {
    lock.lock()
    defer { lock.unlock() }
    return result ?? .failure(InstallerError(L("解压未完成", "Extraction did not finish")))
  }
}
