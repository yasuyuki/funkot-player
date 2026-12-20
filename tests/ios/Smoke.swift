import XCTest

final class Smoke: XCTestCase {
    func testMenu() {
        let app = XCUIApplication(bundleIdentifier: "jp.hatsuboshi.funkotplayer")
        app.launchArguments = ["-AppleLanguages", "(en)"]
        app.launch()
        let menu = app.webViews.buttons["menu"]
        XCTAssertTrue(menu.waitForExistence(timeout: 30))
        menu.tap()
        XCTAssertTrue(app.webViews.buttons["Play history"].waitForExistence(timeout: 10))
        let screenshot = XCTAttachment(screenshot: app.screenshot())
        screenshot.lifetime = .keepAlways
        add(screenshot)
    }
}
