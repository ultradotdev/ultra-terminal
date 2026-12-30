import ApplicationServices
import Foundation

enum SmokeFailure: Error, CustomStringConvertible {
    case message(String)

    var description: String {
        switch self {
        case let .message(message): message
        }
    }
}

final class AccessibilityDriver {
    private let application: AXUIElement

    init(pid: pid_t) throws {
        guard AXIsProcessTrusted() else {
            throw SmokeFailure.message("Accessibility permission is not enabled for this process")
        }
        application = AXUIElementCreateApplication(pid)
        AXUIElementSetMessagingTimeout(application, 2.0)
    }

    private func attribute(_ element: AXUIElement, _ name: String) -> CFTypeRef? {
        var value: CFTypeRef?
        guard AXUIElementCopyAttributeValue(element, name as CFString, &value) == .success else {
            return nil
        }
        return value
    }

    private func stringAttribute(_ element: AXUIElement, _ name: String) -> String {
        guard let value = attribute(element, name) else { return "" }
        if let string = value as? String { return string }
        return String(describing: value)
    }

    func label(_ element: AXUIElement) -> String {
        for name in [kAXTitleAttribute, kAXValueAttribute, kAXDescriptionAttribute, kAXHelpAttribute] {
            let value = stringAttribute(element, name)
            if !value.isEmpty { return value }
        }
        return ""
    }

    func role(_ element: AXUIElement) -> String {
        stringAttribute(element, kAXRoleAttribute)
    }

    private func children(_ element: AXUIElement) -> [AXUIElement] {
        attribute(element, kAXChildrenAttribute) as? [AXUIElement] ?? []
    }

    func elements() throws -> [AXUIElement] {
        guard let windows = attribute(application, kAXWindowsAttribute) as? [AXUIElement],
              !windows.isEmpty else {
            throw SmokeFailure.message("The packaged fixture has no Accessibility window")
        }
        var output: [AXUIElement] = []
        var queue = windows
        var visited = Set<CFHashCode>()
        var index = 0
        while index < queue.count && output.count < 5_000 {
            let element = queue[index]
            index += 1
            guard visited.insert(CFHash(element)).inserted else { continue }
            output.append(element)
            queue.append(contentsOf: children(element))
        }
        return output
    }

    private func normalized(_ value: String) -> String {
        value.split(whereSeparator: { $0.isWhitespace }).joined(separator: " ")
    }

    func find(_ target: String) throws -> AXUIElement? {
        let expected = normalized(target)
        var contained: AXUIElement?
        for element in try elements() {
            let candidate = normalized(label(element))
            if candidate == expected { return element }
            if contained == nil && candidate.contains(expected) { contained = element }
        }
        return contained
    }

    func find(prefix: String) throws -> [AXUIElement] {
        try elements().filter { normalized(label($0)).hasPrefix(prefix) }
    }

    func require(_ target: String) throws -> AXUIElement {
        if let element = try find(target) { return element }
        let visible = try elements().map(label).filter { !$0.isEmpty }.prefix(80).joined(separator: " | ")
        if !visible.contains("Project:") {
            throw SmokeFailure.message(
                "The AccessKit subtree is unavailable to this process. Run scripts/test_macos_ui.sh " +
                "from Codex or Terminal with that application enabled under Privacy & Security > Accessibility."
            )
        }
        throw SmokeFailure.message("Missing Accessibility element: \(target). Visible labels: \(visible)")
    }

    func press(_ target: String) throws {
        let result = AXUIElementPerformAction(try require(target), kAXPressAction as CFString)
        guard result == .success else {
            throw SmokeFailure.message("AXPress failed for \(target): \(result.rawValue)")
        }
        Thread.sleep(forTimeInterval: 0.08)
    }

    func frame(_ target: String) throws -> CGRect {
        let element = try require(target)
        guard let position = attribute(element, kAXPositionAttribute),
              let size = attribute(element, kAXSizeAttribute),
              CFGetTypeID(position) == AXValueGetTypeID(),
              CFGetTypeID(size) == AXValueGetTypeID() else {
            throw SmokeFailure.message("Missing Accessibility bounds for \(target)")
        }
        var origin = CGPoint.zero
        var dimensions = CGSize.zero
        guard AXValueGetValue(position as! AXValue, .cgPoint, &origin),
              AXValueGetValue(size as! AXValue, .cgSize, &dimensions) else {
            throw SmokeFailure.message("Invalid Accessibility bounds for \(target)")
        }
        return CGRect(origin: origin, size: dimensions)
    }

    func unnamedControls() throws -> [String] {
        let roles = [kAXButtonRole as String, kAXRadioButtonRole as String, kAXCheckBoxRole as String]
        return try elements().compactMap { element in
            let value = role(element)
            return roles.contains(value) && label(element).isEmpty ? value : nil
        }
    }
}

func runSmokeTest() throws {
    guard CommandLine.arguments.count == 4,
          let pid = Int32(CommandLine.arguments[1]),
          let cycles = Int(CommandLine.arguments[3]) else {
        throw SmokeFailure.message("usage: test_macos_ui.swift PID FIXTURE_FILE TAB_CYCLES")
    }
    let driver = try AccessibilityDriver(pid: pid)
    let fixtureFile = CommandLine.arguments[2]

    try driver.press("Project: repo-project")
    try driver.press("Project: plain-project")
    for index in 0..<cycles {
        try driver.press("New tab")
        let closes = try driver.find(prefix: "Close tab:")
        guard closes.count >= 4, let closeLabel = closes.map(driver.label).last else {
            throw SmokeFailure.message("New-tab cycle \(index + 1) did not expose a close target")
        }
        try driver.press(closeLabel)
        print("Tab cycle \(index + 1)/\(cycles) passed.")
    }
    let remainingTabs = try driver.find(prefix: "Close tab:").count
    guard remainingTabs == 3 else {
        throw SmokeFailure.message("Tab cycles left \(remainingTabs) tabs instead of the baseline 3")
    }

    try driver.press("Files")
    try driver.press("File: \(fixtureFile)")
    try driver.press("Git")
    try driver.press("Preview")
    try driver.press("Files")

    let panelWidth = try driver.frame("Files tool panel").width
    guard abs(panelWidth - 304.0) <= 1.0 else {
        throw SmokeFailure.message("Files tool panel width was \(panelWidth), expected 304 +/- 1 px")
    }
    let unnamed = try driver.unnamedControls()
    guard unnamed.isEmpty else {
        throw SmokeFailure.message("Found \(unnamed.count) unnamed interactive Accessibility controls")
    }
    print("Packaged UI smoke test passed.")
}

do {
    try runSmokeTest()
} catch {
    fputs("Packaged UI smoke test failed: \(error)\n", stderr)
    exit(1)
}
