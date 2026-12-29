import CoreImage
import CoreText
import SwiftUI
import XCTest
@testable import Stoat

final class PlatformTests: XCTestCase {
    func testActualPathDoesNotFollowReadyHomeRelay() throws {
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        var state = MobileState()
        state.prefs.language = "en"
        state.connection = "connected"
        state.relayStatus = RelayStatus(state: "ready")
        state.link = try decoder.decode(ConnectionPath.self, from: Data(#"{"path":"direct","rtt_ms":12}"#.utf8))
        XCTAssertEqual(state.linkSummary, "Direct · 12 ms")
        state.link = ConnectionPath(path: "unknown", node: "us", rttMs: 15)
        XCTAssertEqual(state.linkSummary, "Connected")
        state.link = ConnectionPath(path: "relay", node: "us", rttMs: nil)
        XCTAssertEqual(state.linkSummary, "US relay")
        state.link = ConnectionPath(path: "relay", node: "private", rttMs: 9)
        state.prefs.language = "zh"
        XCTAssertEqual(state.linkSummary, "自定义中继 · 9 ms")
        state.relayUrl = "https://relay.example/"
        XCTAssertFalse(state.canRenewRelay)
        state.connection = "relay_expired"
        XCTAssertTrue(state.canRenewRelay)
        XCTAssertNil(state.nextDelay(now: 100, linkWakeMs: 0))
        state.connection = "revoked"
        XCTAssertFalse(state.canRenewRelay)
    }

    @MainActor
    func testRetryControlsFitNarrowScreens() {
        var state = MobileState()
        state.prefs.language = "en"
        state.connection = "offline"
        state.retrying = true
        state.retryAtMs = UInt64(Date().timeIntervalSince1970 + 12) * 1000
        let banner = RetryStatus(state: state, retry: { XCTFail() }, stop: { XCTFail() })
            .environment(\.dynamicTypeSize, .xxLarge)
            .frame(width: 280)
        let host = UIHostingController(rootView: banner)
        let size = host.sizeThatFits(in: CGSize(width: 280, height: 600))
        XCTAssertEqual(size.width, 280, accuracy: 1)
        XCTAssertGreaterThanOrEqual(size.height, 80)
    }

    func testForegroundWakeupIsEventDrivenWithoutPairing() {
        var state = MobileState()
        XCTAssertNil(state.nextDelay(now: 100))
        state.cloud = SyncState(epoch: 2, status: "changed", automatic: true, pendingLocal: true, wakeMs: 3000)
        XCTAssertEqual(state.nextDelay(now: 100), .seconds(3))
        state.cloud?.wakeMs = 150
        XCTAssertEqual(state.nextDelay(now: 100), .milliseconds(150))
        state.connection = "connected"
        state.terminal = true
        XCTAssertEqual(state.nextDelay(now: 100), .milliseconds(120))
        XCTAssertEqual(state.nextDelay(now: 100, linkWakeMs: 24), .milliseconds(24))
        XCTAssertEqual(state.nextDelay(now: 100, linkWakeMs: 1000), .milliseconds(150))
        XCTAssertEqual(state.nextDelay(now: 100, linkWakeMs: 0), .milliseconds(150))
        state.cloud = nil
        XCTAssertNil(state.nextDelay(now: 100, linkWakeMs: 0))
        XCTAssertEqual(state.nextDelay(now: 100, linkWakeMs: 1000), .seconds(1))
    }

    @MainActor
    func testReviewInCompactWidthAndHistoryPolicy() throws {
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        let snapshot = Data("""
        {"epoch":4,"status":"review","automatic":false,"pending_local":true,"revision":3,
         "review":{"id":41,"reason":"conflict","revision":4,"can_confirm":false,"cloud_changes":[],
                   "changes":[{"field":"theme","title":"Theme","local":"Light","cloud":"Dark",
                               "choice":null,"conflict":true}]}}
        """.utf8)
        let sync = try decoder.decode(SyncState.self, from: snapshot)
        let review = try XCTUnwrap(sync.review)
        XCTAssertTrue(sync.blocksFile)
        XCTAssertTrue(review.changes[0].conflict)
        XCTAssertFalse(review.canConfirm)
        XCTAssertNil(review.changes[0].choice)
        let content = ReviewContent(review: review, prefs: MobilePreferences(language: "en")) { _, _ in
            XCTFail("Rendering a review must not send a decision")
        }
        let host = UIHostingController(rootView: VStack { content }.frame(width: 288))
        let size = host.sizeThatFits(in: CGSize(width: 288, height: 720))
        XCTAssertEqual(size.width, 288, accuracy: 1)
        XCTAssertGreaterThan(size.height, 100)
        let list = Data("""
        {"epoch":4,"status":"idle","automatic":false,"pending_local":false,
         "history":{"status":"ready","id":42,"enabled":false,"current_revision":3,"versions":[]}}
        """.utf8)
        let catalog = try decoder.decode(SyncState.self, from: list)
        XCTAssertTrue(catalog.blocksFile)
        XCTAssertEqual(catalog.history?.enabled, false)
        XCTAssertEqual(catalog.history?.currentRevision, 3)
        XCTAssertEqual(catalog.history?.versions, [])
    }

    func testKeychainUsesIndependentRecordsAndReplacesExistingValues() throws {
        let id = UUID().uuidString
        let record = DeviceCredential(service: .pairing, account: id)
        let other = DeviceCredential(service: .account, account: id)
        defer {
            try? record.clear()
            try? other.clear()
        }
        XCTAssertNil(try record.read())
        try record.save("test-a")
        XCTAssertNil(try other.read())
        XCTAssertEqual(try record.read(), "test-a")
        try other.saveData(Data("test-login".utf8))
        try other.saveData(Data("test-revoke".utf8))
        XCTAssertEqual(try record.read(), "test-a")
        try record.save("test-b")
        XCTAssertEqual(try record.read(), "test-b")
        try record.clear()
        try record.clear()
        XCTAssertNil(try record.read())
        XCTAssertEqual(try other.readData(), Data("test-revoke".utf8))
        try record.save("test-c")
        try other.clear()
        XCTAssertEqual(try record.read(), "test-c")
    }

    @MainActor
    func testOnlyPairingCodesAreAccepted() {
        XCTAssertFalse(MobileStore.validCode("https://example.com"))
        XCTAssertFalse(MobileStore.validCode("stoat://pair/v1/"))
        XCTAssertFalse(MobileStore.validCode("stoat://pair/v1/x y"))
        XCTAssertFalse(MobileStore.validCode("stoat://pair/v1/" + String(repeating: "A", count: 8192)))
        XCTAssertTrue(MobileStore.validCode("stoat://pair/v1/opaque-payload"))
    }

    @MainActor
    func testRustStoreAndNativePreferences() async throws {
        let store = MobileStore()
        store.scene(.active)
        let original = store.state.prefs
        var next = original
        next.chatSize = 18
        next.theme = "dark"
        store.save(next)
        try await Task.sleep(for: .milliseconds(500))
        XCTAssertNil(store.failure)
        XCTAssertEqual(store.state.prefs.chatSize, 18)
        XCTAssertEqual(store.state.prefs.theme, "dark")
        store.scene(.background)
        store.scene(.active)
        try await Task.sleep(for: .milliseconds(350))
        XCTAssertEqual(store.state.connection, "unpaired")
        XCTAssertEqual(store.state.prefs.chatSize, 18)
        store.save(original)
        store.scene(.background)
    }

    @MainActor
    func testPackagedSymbolsAndFont() {
        XCTAssertNotNil(UIFont(name: "JetBrainsMono-Regular", size: 14))
        for name in ["stoat", "pi", "pi-active", "claude", "codex", "menu", "arrow-up", "stop", "settings", "terminal"] {
            XCTAssertNotNil(UIImage(named: "stoat-" + name), name)
        }
    }

    func testSettingsFileSizeAndEncoding() throws {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        let url = dir.appendingPathComponent(SettingsFile.filename)
        let valid = Data("{}".utf8) + Data(repeating: 32, count: SettingsFile.limit - 2)
        try valid.write(to: url)
        XCTAssertEqual(try SettingsFile.read(url).utf8.count, SettingsFile.limit)
        let link = dir.appendingPathComponent("link.json")
        try FileManager.default.createSymbolicLink(at: link, withDestinationURL: url)
        XCTAssertThrowsError(try SettingsFile.read(link))
        for data in [Data(), Data([0xc3]), valid + Data([32])] {
            try data.write(to: url)
            XCTAssertThrowsError(try SettingsFile.read(url))
        }
        XCTAssertThrowsError(try SettingsFile.read(dir))
    }

    @MainActor
    func testGuestExportAndReviewRequireConfirmation() async throws {
        let store = MobileStore()
        func command(_ action: String, _ value: String = "") async throws {
            let revision = store.state.revision
            store.call("sync_settings", ["action": action, "value": value])
            for _ in 0..<100 where store.state.revision == revision {
                try await Task.sleep(for: .milliseconds(20))
            }
        }
        try await command("export")
        let original = store.state.prefs
        let content = try XCTUnwrap(store.state.syncPreview)
        var object = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(content.utf8)) as? [String: Any])
        XCTAssertEqual(object["version"] as? Int, 1)
        XCTAssertNil(object["default_agents"])
        XCTAssertNil(object["secret"])
        XCTAssertEqual(store.state.syncSignedIn, false)
        try await command("cancel_file", content)
        object["chat_size"] = original.chatSize == 18 ? 16 : 18
        let edited = String(decoding: try JSONSerialization.data(withJSONObject: object), as: UTF8.self)
        try await command("import", edited)
        let review = try XCTUnwrap(store.state.syncPreview)
        XCTAssertEqual(store.state.syncStatus, "import")
        XCTAssertEqual(store.state.prefs, original)
        try await command("cancel_file", review)
        XCTAssertEqual(store.state.prefs, original)
        try await command("import", edited)
        try await command("apply_file", review)
        XCTAssertEqual(store.state.syncStatus, "applied")
        XCTAssertEqual(store.state.prefs.chatSize, object["chat_size"] as? Int)
        store.save(original)
    }

    func testRelayImportSizeAndAddressPrivacy() throws {
        let path = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: path) }
        try Data(repeating: 97, count: 8193).write(to: path)
        XCTAssertThrowsError(try RelayFile.read(path))
        try Data("{}".utf8).write(to: path)
        XCTAssertEqual(try RelayFile.read(path), "{}")
        XCTAssertNil(RelayFile.displayAddress("https://invalid@example.org"))
        XCTAssertNil(RelayFile.displayAddress("https://example.org/?key=example"))
        XCTAssertEqual(RelayFile.displayAddress("https://127.0.0.1:32443/"), "https://127.0.0.1:32443")
    }

    @MainActor
    func testUnicodeTerminalSelectionAndCursor() {
        let text = "🧪批准 Run "
        let run = TerminalRun(start: 2, end: 4, fg: 0x123456, bg: 0xABCDEF,
                              bold: true, italic: false, underline: true, inverse: true)
        let cursor = text.utf16.count - 1
        var prefs = MobilePreferences()
        prefs.cursor = "underline"
        let view = TerminalText(text: text, runs: [run], cursor: cursor, prefs: prefs)
        let styled = view.styled(dark: false)
        XCTAssertEqual(styled.string, text)
        XCTAssertEqual(styled.attribute(.foregroundColor, at: 2, effectiveRange: nil) as? UIColor,
                       UIColor(red: 171 / 255, green: 205 / 255, blue: 239 / 255, alpha: 1))
        XCTAssertNil(styled.attribute(.backgroundColor, at: 1, effectiveRange: nil))
        XCTAssertEqual(styled.attribute(.underlineStyle, at: cursor, effectiveRange: nil) as? Int,
                       NSUnderlineStyle.thick.rawValue)
        XCTAssertNotNil(styled.attribute(.strokeWidth, at: 2, effectiveRange: nil))
    }

    func testTerminalBurstIsOrderedAndBoundToOnePane() {
        var queue = TerminalBurst()
        let values = ["中文", "  ", String(repeating: "Native front end ", count: 600),
                      "\u{7f}", "\u{1b}[A", "\r"]
        for value in values {
            XCTAssertTrue(queue.append(value, to: "first"))
        }
        XCTAssertFalse(queue.append("other", to: "second"))
        XCTAssertEqual(queue.take(for: "first"), values.joined())
        XCTAssertNil(queue.take(for: "first"))
        XCTAssertTrue(queue.append("stale", to: "first"))
        XCTAssertNil(queue.take(for: "second"))
        XCTAssertNil(queue.take(for: "first"))
        XCTAssertFalse(queue.append(String(repeating: "字", count: 32769), to: "first"))
    }

    @MainActor
    func testTerminalInputRetainsMarkedTextUntilCommit() {
        let view = TerminalInput.Input()
        view.delegate = view
        var sent = [String]()
        view.output = { sent.append($0) }
        view.setMarkedText("ni", selectedRange: NSRange(location: 2, length: 0))
        view.textViewDidChange(view)
        XCTAssertTrue(sent.isEmpty)
        view.setMarkedText("你", selectedRange: NSRange(location: 1, length: 0))
        XCTAssertTrue(sent.isEmpty)
        view.unmarkText()
        view.insertText("  abc")
        view.deleteBackward()
        view.insertText("\n")
        XCTAssertEqual(sent.joined(), "你  abc\u{7f}\r")
    }

    @MainActor
    func testProgrammingLigatureFeatureChangesTheGlyphs() {
        func glyphs(_ enabled: Bool) -> [CGGlyph] {
            var prefs = MobilePreferences()
            prefs.ligatures = enabled
            let text = TerminalText(text: "=> != <= ->", runs: [], cursor: -1, prefs: prefs).styled(dark: false)
            let line = CTLineCreateWithAttributedString(text)
            return (CTLineGetGlyphRuns(line) as! [CTRun]).flatMap { run in
                var values = [CGGlyph](repeating: 0, count: CTRunGetGlyphCount(run))
                CTRunGetGlyphs(run, CFRange(location: 0, length: 0), &values)
                return values
            }
        }
        XCTAssertNotEqual(glyphs(false), glyphs(true))
    }

    @MainActor
    func testQRImageImportRejectsAmbiguousAndMalformedImages() throws {
        func qr(_ strings: [String]) throws -> Data {
            let renderer = UIGraphicsImageRendererFormat()
            renderer.scale = 1
            let tiles = try strings.map { value -> UIImage in
                let filter = try XCTUnwrap(CIFilter(name: "CIQRCodeGenerator"))
                filter.setValue(Data(value.utf8), forKey: "inputMessage")
                let output = try XCTUnwrap(filter.outputImage)
                let ci = CIContext(options: [.useSoftwareRenderer: true])
                return try UIImage(cgImage: XCTUnwrap(ci.createCGImage(output, from: output.extent)))
            }
            return UIGraphicsImageRenderer(size: CGSize(width: tiles.count * 360, height: 360), format: renderer).pngData { canvas in
                canvas.cgContext.setFillColor(UIColor.white.cgColor)
                canvas.cgContext.fill(CGRect(x: 0, y: 0, width: tiles.count * 360, height: 360))
                canvas.cgContext.interpolationQuality = .none
                for (i, image) in tiles.enumerated() {
                    image.draw(in: CGRect(x: 32 + 360 * i, y: 32, width: 296, height: 296))
                }
            }
        }
        let fake = "stoat://pair/v1/test-qr-parser-only"
        XCTAssertEqual(try ConnectComputer.readQR(qr([fake])), fake)
        XCTAssertNil(try ConnectComputer.readQR(qr(["https://example.org"])))
        XCTAssertNil(try ConnectComputer.readQR(qr([fake, fake + "-other"])))
        XCTAssertNil(ConnectComputer.readQR(Data([1, 2, 3])))
        XCTAssertNil(ConnectComputer.readQR(nil))
    }

    func testDefaultAgentUsesOnlyOnlineHostChoices() {
        var state = MobileState()
        state.hosts = [MobileHost(name: "", label: "Local", defaultAgent: "claude", online: true, agents: ["claude", "pi"])]
        XCTAssertEqual(state.defaultAgent(on: ""), "claude")
        state.prefs.defaultAgents[""] = "pi"
        XCTAssertEqual(state.defaultAgent(on: ""), "pi")
        state.hosts[0].online = false
        XCTAssertNil(state.defaultAgent(on: ""))
        state.hosts[0].online = true
        state.hosts[0].agents = ["codex"]
        XCTAssertEqual(state.defaultAgent(on: ""), "codex")
        state.hosts[0].agents = ["codex", "other"]
        XCTAssertEqual(state.agents(on: ""), ["codex"])
    }
}

extension PlatformTests {
    func testReplyKeepsMarkdownStructureAndEmptyCells() throws {
        let document = ChatDocument("""
        ## 发布 **摘要**

        > 检查结果

        1. 第一项
           - `inline`

        | 文件 | 状态 | 说明 |
        |:-----|:---:|-----:|
        | [A](https://example.com/a) | | **完成** |
        | | ✅ | 中文 |

        ```swift
        let x = "[literal](https://example.com)"
        ```
        """)
        XCTAssertEqual(document.blocks.count, 6)
        guard document.blocks.count == 6,
              case let .paragraph(heading) = document.blocks[0],
              case let .paragraph(quote) = document.blocks[1],
              case let .paragraph(first) = document.blocks[2],
              case let .paragraph(nested) = document.blocks[3],
              case let .table(table) = document.blocks[4],
              case let .code(code, language) = document.blocks[5]
        else { return XCTFail("Unexpected block order") }
        XCTAssertEqual(heading.heading, 2)
        XCTAssertEqual(String(heading.content.characters), "发布 摘要")
        XCTAssertTrue(quote.quote)
        XCTAssertEqual(first.marker, "1.")
        XCTAssertEqual(nested.marker, "•")
        XCTAssertEqual(nested.indent, 2)
        XCTAssertEqual(table.rows.count, 3)
        XCTAssertEqual(table.rows[1][0].link?.absoluteString, "https://example.com/a")
        XCTAssertTrue(table.rows[1][1].characters.isEmpty)
        XCTAssertTrue(table.rows[1][2].inlinePresentationIntent?.contains(.stronglyEmphasized) == true)
        XCTAssertEqual(String(table.rows[2][1].characters), "✅")
        XCTAssertEqual(language, "swift")
        XCTAssertEqual(code.trimmingCharacters(in: .newlines), #"let x = "[literal](https://example.com)""#)
    }

    func testAgentLinksAllowWebOnly() throws {
        let document = ChatDocument("""
        https://example.org [url](http://example.net) [path](file:///test)
        [app](stoat://pair/v1/test) [bad](javascript:alert) [login](https://user:pwd@example.net)
        """)
        guard case let .paragraph(block) = document.blocks.first else { return XCTFail("No paragraph") }
        XCTAssertEqual(block.content.runs.compactMap { $0.link?.host }, ["example.org", "example.net"])
        XCTAssertTrue(String(block.content.characters).contains("path\napp bad login"))
    }

    func testThoughtSummaryToolChainAndFileDiffUseOnlyStructuredFields() throws {
        let payload = #"""
        [
          {"role":"thinking","text":"**进度**","detail":""},
          {"role":"tool","text":"ls","detail":"sample.txt"},
          {"role":"tool","text":"apply_patch","detail":"success"},
          {"role":"file","text":"sample.txt","detail":"-one\n+two","added":1,"removed":1},
          {"role":"reply","text":"done","detail":""}
        ]
        """#
        let entries = try JSONDecoder().decode([MobileEntry].self, from: Data(payload.utf8))
        XCTAssertEqual(entries.map(\.expandedText), ["**进度**", "sample.txt", "success", "-one\n+two", ""])
        XCTAssertEqual(entries[3].added, 1)
        XCTAssertEqual(entries[3].removed, 1)
    }

    func testModelKeepsOnlySupportedEffort() throws {
        let payload = """
        {"model":"beta","effort":"high","models":[
          {"id":"alpha","label":"Alpha","efforts":["low","medium"],"default_effort":"medium"},
          {"id":"beta","label":"Beta","efforts":["medium","high"],"default_effort":"medium"},
          {"id":"gamma","label":"Gamma","efforts":[],"default_effort":""}
        ]}
        """
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        let choices = try decoder.decode(AgentChoices.self, from: Data(payload.utf8))
        XCTAssertEqual(choices.selected?.label, "Beta")
        XCTAssertEqual(choices.models[0].compatibleEffort(choices.effort), "medium")
        XCTAssertEqual(choices.models[1].compatibleEffort(choices.effort), "high")
        XCTAssertEqual(choices.models[2].compatibleEffort(choices.effort), "")
    }

    func testInitialSelectionFallsBackToFirstAvailableAgent() {
        var state = MobileState()
        state.agents = ["pi", "claude", "codex"]
        XCTAssertEqual(state.defaultAgent(on: ""), "codex")
        state.agents.removeLast()
        XCTAssertEqual(state.defaultAgent(on: ""), "claude")
        state.agents.removeAll()
        XCTAssertNil(state.defaultAgent(on: ""))
    }
}
