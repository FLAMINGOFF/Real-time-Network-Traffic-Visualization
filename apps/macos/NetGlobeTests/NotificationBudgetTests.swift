import Foundation
import XCTest

@testable import NetGlobe

final class NotificationBudgetTests: XCTestCase {
  func testRollingLimitsAndExpiry() {
    let now = Date(timeIntervalSince1970: 100_000)
    var budget = NotificationBudget()
    for offset in [0.0, 10, 20] {
      let time = now.addingTimeInterval(offset)
      XCTAssertTrue(budget.hasRoom(at: time))
      budget.deliveries.append(time)
    }
    XCTAssertFalse(budget.hasRoom(at: now.addingTimeInterval(599)))
    XCTAssertTrue(budget.hasRoom(at: now.addingTimeInterval(600)))
    budget.deliveries = (0..<20).map { now.addingTimeInterval(-Double($0) * 1800) }
    XCTAssertFalse(budget.hasRoom(at: now))
    XCTAssertTrue(budget.hasRoom(at: now.addingTimeInterval(86_400)))
    XCTAssertTrue(budget.deliveries.isEmpty)
  }
}
