import XCTest
@testable import tauri_plugin_weighing_scale

final class WeighingScalePluginTests: XCTestCase {
    func testCreates() throws {
        let plugin = WeighingScalePlugin()
        XCTAssertNotNil(plugin)
    }
}
