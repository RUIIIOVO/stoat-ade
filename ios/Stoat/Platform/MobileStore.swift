import Foundation
import Network
import SwiftUI

struct ClosePrompt: Decodable, Equatable {
    let task: Bool
    let input: String
}

struct MobileSession: Codable, Equatable, Identifiable {
    var id, title, cwd, host, kind, status: String
    var online, unread: Bool
}

struct MobileHost: Codable, Equatable, Identifiable {
    var name: String
    var label: String
    var defaultAgent: String?
    var online: Bool
    var agents: [String]
    var id: String {
        name
    }
}

struct DeliveryReview: Decodable, Equatable {
    let ticket: UInt64
    let target, caption, text: String
}

struct MobileEntry: Codable, Equatable {
    var role, text, detail: String
    var added, removed: Int?

    var expandedText: String {
        switch role {
        case "thinking": text
        case "file", "tool": detail
        default: ""
        }
    }
}

struct AgentModel: Decodable, Equatable, Identifiable {
    let id, label: String
    let efforts: [String]
    let defaultEffort: String

    func compatibleEffort(_ current: String) -> String {
        if efforts.contains(current) { return current }
        return efforts.contains(defaultEffort) ? defaultEffort : efforts.first ?? ""
    }
}

struct AgentChoices: Decodable, Equatable {
    let models: [AgentModel]
    let model, effort: String

    var selected: AgentModel? {
        models.first { $0.id == model }
    }
}

struct TerminalRun: Decodable, Equatable {
    var start, end, fg, bg: Int
    var bold, italic, underline, inverse: Bool
}

struct MobilePreferences: Codable, Equatable {
    var language = "auto"
    var theme = "auto"
    var chatSize = 16
    var terminalSize = 14
    var sendOnEnter = false
    var lineHeight = 1.5
    var cursor = "block"
    var ligatures = false
    var restore = true
    var confirm = true
    var startTerminal = false
    var defaultAgents: [String: String] = [:]
}

struct DraftPreview: Decodable, Equatable, Identifiable {
    let id: String
    let text: String
}

struct AccountInfo: Decodable, Equatable {
    let status, message, emailHint: String
    let busy, retry, canLogin, canRetry, canLogout: Bool
    let providers: [String]
    var linkable: [String]? = nil
    var linkProvider: String? = nil
    var linkCode: String? = nil
    let emailEnabled: Bool
    let expiresAt: UInt64
}

struct ConnectionPath: Decodable, Equatable {
    let path: String
    let node: String?
    let rttMs: UInt64?
}

struct RelayStatus: Decodable, Equatable {
    let state: String
}

/// Secrets never enter the observable state, accessibility hierarchy or app logs.
struct MobileState: Decodable, Equatable {
    var connection = "unpaired"
    var computer = ""
    var verification = ""
    var recoverable: [String]? = nil
    var preview: DraftPreview? = nil
    var relayUrl = ""
    var relayTarget = ""
    var relayStatus: RelayStatus?
    var link: ConnectionPath?
    var retryAtMs: UInt64?
    var retrying = false
    var relayUpdating = false
    var officialRelay = false
    var busy = false
    var error = ""
    var sessions: [MobileSession] = []
    var hosts: [MobileHost] = []
    var active = ""
    var entries: [MobileEntry] = []
    var choices: AgentChoices?
    var screen = ""
    var runs: [TerminalRun] = []
    var cursor = -1
    var draft = ""
    var recipient = ""
    var terminal = false
    var terminalReady = false
    var confirmClose: String?
    var closePrompt: ClosePrompt?
    var delivery: DeliveryReview?
    var agents: [String] = []
    var prefs = MobilePreferences()
    var account: AccountInfo? = nil
    var syncLogin: String? = nil
    var syncCheck: String? = nil
    var syncSignedIn: Bool? = nil
    var cloud: SyncState? = nil
    var syncStatus: String? = nil
    var syncPreview: String? = nil
    var revision: UInt64 = 0
}

private struct VaultRequest: Decodable {
    let id: UInt64
    let op: String
}

private struct Response: Decodable {
    let state: MobileState?
    let linkWakeMs: Int?
    let accountVault: VaultRequest?
    let secret: String
    let forgetSecret: Bool
    let relaySave: UInt64?

    enum CodingKeys: String, CodingKey { case unchanged, secret, forgetSecret, accountVault, linkWakeMs, relaySave }

    init(from decoder: Decoder) throws {
        let fields = try decoder.container(keyedBy: CodingKeys.self)
        relaySave = try fields.decodeIfPresent(UInt64.self, forKey: .relaySave)
        linkWakeMs = try fields.decodeIfPresent(Int.self, forKey: .linkWakeMs)
        if try fields.decodeIfPresent(Bool.self, forKey: .unchanged) == true {
            state = nil
            accountVault = nil
            secret = ""
            forgetSecret = false
            return
        }
        state = try MobileState(from: decoder)
        accountVault = try fields.decodeIfPresent(VaultRequest.self, forKey: .accountVault)
        secret = try fields.decode(String.self, forKey: .secret)
        forgetSecret = try fields.decode(Bool.self, forKey: .forgetSecret)
    }
}

enum MobileFailure: Error {
    case initialization, invalidReply, keychain

    var localized: String {
        switch self {
        case .initialization: String(localized: "Unable to start the session service.")
        case .invalidReply: String(localized: "Could not read the computer’s response.")
        case .keychain: String(localized: "Unlock your device to access the pairing key.")
        }
    }
}

/// All calls, including Keychain access, run on the same private serial queue.
private final class Engine: @unchecked Sendable {
    private let name: String
    init(name: String) {
        self.name = name
    }

    private var handle: UnsafeMutableRawPointer?
    private var loadedCredential = false
    private var deletionPending = false
    private var pairingWarningShown = false
    private let credential = DeviceCredential(service: .pairing)
    private let account = DeviceCredential(service: .account)
    private let decoder: JSONDecoder = {
        let value = JSONDecoder()
        value.keyDecodingStrategy = .convertFromSnakeCase
        return value
    }()

    deinit {
        if let handle {
            stoat_mobile_drop(handle)
        }
    }

    private func create() throws {
        var directory = try FileManager.default.url(
            for: .applicationSupportDirectory, in: .userDomainMask, appropriateFor: nil, create: true
        ).appendingPathComponent("Stoat", isDirectory: true)
        try FileManager.default.createDirectory(
            at: directory, withIntermediateDirectories: true,
            attributes: [.protectionKey: FileProtectionType.completeUntilFirstUserAuthentication]
        )
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        try directory.setResourceValues(values)
        handle = stoat_mobile_new(directory.path, name)
        guard handle != nil else { throw MobileFailure.initialization }
        let language = Locale.preferredLanguages.first?.hasPrefix("zh") == true ? "zh" : "en"
        _ = try invoke(JSONSerialization.data(withJSONObject: ["op": "locale", "language": language]))
    }

    private func invoke(_ request: Data) throws -> Response {
        guard let handle else { throw MobileFailure.initialization }
        let string = String(decoding: request, as: UTF8.self)
        guard let reply = stoat_mobile_call(handle, string) else { throw MobileFailure.invalidReply }
        defer { stoat_mobile_free(reply) }
        let data = Data(bytes: reply, count: strlen(reply))
        let decoded = try decoder.decode(Response.self, from: data)
        if let task = decoded.accountVault { handleAccount(task, handle) }
        if let id = decoded.relaySave {
            // A failed token update must never trigger the initial pairing
            // failure path (forget/revoke). Keep the previous Keychain item.
            let saved = !decoded.secret.isEmpty && (try? credential.save(decoded.secret)) != nil
            let acknowledgement = try JSONSerialization.data(withJSONObject: [
                "op": "relay_saved", "id": id, "success": saved
            ])
            return try invoke(acknowledgement)
        }
        return decoded
    }

    // This runs on the private bridge queue. Keychain errors go back to the
    // account state machine, never through the pairing error and reset path.
    private func handleAccount(_ task: VaultRequest, _ handle: UnsafeMutableRawPointer) {
        var data = Data()
        var success = false
        defer {
            data.withUnsafeBytes { bytes in
                stoat_mobile_account_complete(handle, task.id, success,
                                              bytes.bindMemory(to: UInt8.self).baseAddress, bytes.count)
            }
            data.resetBytes(in: data.startIndex ..< data.endIndex)
        }
        do {
            switch task.op {
            case "load": data = try account.readData() ?? Data()
            case "store":
                guard let value = stoat_mobile_account_value(handle, task.id) else { return }
                defer { stoat_mobile_free(value) }
                var record = Data(bytes: value, count: strlen(value))
                defer { record.resetBytes(in: record.startIndex ..< record.endIndex) }
                try account.saveData(record)
            case "clear": try account.clear()
            default: return
            }
            success = true
        } catch {
            success = false
        }
    }

    private func preparePairing() throws {
        if deletionPending {
            try credential.clear()
            deletionPending = false
        }
        if !loadedCredential {
            if let secret = try credential.read() {
                let command = try JSONSerialization.data(withJSONObject: ["op": "restore", "secret": secret])
                let initial = try invoke(command)
                try persist(initial)
            }
            loadedCredential = true
        }
    }

    func execute(_ request: Data, op: String) throws -> (state: MobileState?, linkWakeMs: Int?) {
        if handle == nil { try create() }
        do {
            try preparePairing()
            pairingWarningShown = false
        } catch MobileFailure.keychain {
            // Device lock can prevent the pairing Keychain record from
            // loading. Continue the independent account flow and preferences,
            // but never expose a workspace until pairing storage is usable.
            guard ["poll", "sync_settings", "sync_cloud", "sync_foreground", "prefs"].contains(op) else { throw MobileFailure.keychain }
            let reply = try invoke(request)
            guard var snapshot = reply.state else { return (nil, reply.linkWakeMs) }
            guard ["unpaired", "revoked"].contains(snapshot.connection),
                  reply.secret.isEmpty else { throw MobileFailure.keychain }
            if !pairingWarningShown {
                snapshot.error = MobileFailure.keychain.localized
                pairingWarningShown = true
            }
            return (snapshot, reply.linkWakeMs)
        }
        let reply = try invoke(request)
        try persist(reply)
        return (reply.state, reply.linkWakeMs)
    }

    private func persist(_ reply: Response) throws {
        if reply.forgetSecret || reply.state?.connection == "revoked" {
            deletionPending = true
            try credential.clear()
            deletionPending = false
        } else if !reply.secret.isEmpty {
            do {
                try credential.save(reply.secret)
            } catch {
                // A connection that cannot be owned by this device must not be
                // left running when the UI reports pairing failure.
                _ = try? invoke(Data(#"{"op":"forget"}"#.utf8))
                throw MobileFailure.keychain
            }
        }
    }
}

/// Preserve the exact committed bytes, including backspace and CR. An
/// unfinished burst can only be drained by its original pane.
struct TerminalBurst {
    static let limit = 96 * 1024
    private(set) var pane: String?
    private var text = ""

    mutating func append(_ value: String, to id: String) -> Bool {
        guard !id.isEmpty, pane == nil || pane == id,
              value.utf8.count + text.utf8.count <= Self.limit else { return false }
        pane = id
        text.append(contentsOf: value)
        return true
    }

    mutating func take(for id: String) -> String? {
        defer { self = TerminalBurst() }
        return pane == id && !text.isEmpty ? text : nil
    }
}

@MainActor
final class MobileStore: ObservableObject {
    @Published private(set) var state = MobileState(connection: "loading")
    @Published private(set) var connectionPending = false
    @Published var failure: String?
    private let engine = Engine(name: UIDevice.current.userInterfaceIdiom == .pad ? "iPad" : "iPhone")
    private let queue = DispatchQueue(label: "stoat.mobile.bridge", qos: .userInitiated)
    private var polling: Task<Void, Never>?
    private var pendingPoll = false
    private var receivedSnapshot = false
    private var linkWakeMs: Int?
    private var foreground = false
    private var pathMonitor: NWPathMonitor?
    private var previousPath: NWPath?
    private var pathHint: Task<Void, Never>?
    private var sequence: UInt64 = 0
    private var lastEdit: UInt64 = 0
    private var lastPrefs: UInt64 = 0
    private var input = TerminalBurst()
    private var inputTimer: Task<Void, Never>?

    var scheme: ColorScheme? {
        switch state.prefs.theme {
        case "light": .light
        case "dark": .dark
        default: nil
        }
    }

    private func updateNetworkMonitor() {
        guard foreground, state.connected || state.retrying || state.connection == "connecting" else {
            pathHint?.cancel()
            pathHint = nil
            pathMonitor?.cancel()
            pathMonitor = nil
            previousPath = nil
            return
        }
        guard pathMonitor == nil else { return }
        let monitor = NWPathMonitor()
        pathMonitor = monitor
        monitor.pathUpdateHandler = { [weak self, weak monitor] path in
            Task { @MainActor in
                guard let self, let monitor, monitor === self.pathMonitor else { return }
                let before = self.previousPath
                self.previousPath = path
                guard before != path, before != nil || self.state.retrying else { return }
                self.pathHint?.cancel()
                self.pathHint = Task { @MainActor [weak self, weak monitor] in
                    do { try await Task.sleep(for: .milliseconds(350)) } catch { return }
                    guard let self, let monitor, self.pathMonitor === monitor else { return }
                    self.dispatch("network_change", [:])
                }
            }
        }
        monitor.start(queue: queue)
    }

    func scene(_ phase: ScenePhase) {
        defer { updateNetworkMonitor() }
        switch phase {
        case .active:
            foreground = true
            call("sync_foreground", ["active": true])
        case .inactive:
            if foreground { call("sync_foreground", ["active": false]) }
            foreground = false
            polling?.cancel()
            polling = nil
        case .background:
            foreground = false
            polling?.cancel()
            polling = nil
            if sequence != 0 {
                // The serial queue, rather than a potentially stale view, knows
                // whether this connection needs to resume on the next activation.
                call("sync_foreground", ["active": false, "suspend": true])
            }
        @unknown default: break
        }
    }

    private func schedule() {
        polling?.cancel()
        polling = nil
        guard foreground, !pendingPoll,
              let delay = state.nextDelay(now: Date().timeIntervalSince1970, linkWakeMs: linkWakeMs)
        else { return }
        polling = Task { [weak self] in
            do { try await Task.sleep(for: delay) } catch { return }
            if !Task.isCancelled, self?.foreground == true { self?.call("poll") }
        }
    }

    func sync(_ cloud: SyncState, _ action: String, _ fields: [String: Any] = [:]) {
        var request = fields
        request["action"] = action
        call("sync_cloud", ["epoch": cloud.epoch, "request": request])
    }

    func importRelay(from url: URL) async {
        guard !connectionPending, !state.busy, state.canSetRelay || state.canRenewRelay else { return }
        let renewal = state.canRenewRelay
        let connection = state.connection
        let address = state.relayUrl
        let target = state.relayTarget
        connectionPending = true
        let config = try? await RelayFile.load(url)
        connectionPending = false
        guard !Task.isCancelled, !state.busy, state.connection == connection,
              state.relayUrl == address, state.relayTarget == target,
              renewal ? state.canRenewRelay : state.canSetRelay else { return }
        guard let config else {
            failure = state.relayFileError
            return
        }
        call(renewal ? "renew_relay" : "import_relay", ["config": config])
    }

    func pair(_ code: String) {
        guard state.connection == "unpaired" || state.connection == "revoked",
              !state.busy, !connectionPending else { return }
        let trimmed = code.trimmingCharacters(in: .whitespacesAndNewlines)
        guard Self.validCode(trimmed) else {
            failure = state.t("请使用电脑上 Stoat 显示的配对码。", "Use the pairing code shown by Stoat on your computer.")
            return
        }
        call("pair", ["code": trimmed])
    }

    nonisolated static func validCode(_ code: String) -> Bool {
        let prefix = "stoat://pair/v1/"
        let bytes = code.utf8
        guard bytes.count > prefix.utf8.count, bytes.count <= 4096,
              bytes.starts(with: prefix.utf8) else { return false }
        return bytes.dropFirst(prefix.utf8.count).allSatisfy {
            switch $0 {
            case 45, 48 ... 57, 65 ... 90, 95, 97 ... 122: true
            default: false
            }
        }
    }

    func save(_ prefs: MobilePreferences) {
        let encoder = JSONEncoder()
        encoder.keyEncodingStrategy = .convertToSnakeCase
        guard let data = try? encoder.encode(prefs),
              let object = try? JSONSerialization.jsonObject(with: data) else { return }
        call("prefs", ["prefs": object])
    }

    func call(_ op: String, _ fields: [String: Any] = [:]) {
        if op == "write" {
            guard state.terminalReady, let text = fields["text"] as? String, !text.isEmpty else { return }
            let id = fields["expected"] as? String ?? state.active
            guard id == state.active else { return }
            if !input.append(text, to: id) {
                flushInput()
                guard input.append(text, to: id) else {
                    failure = state.t("输入过长，请分段发送。", "Send smaller sections of text.")
                    return
                }
            }
            // Flush immediately at interactive boundaries. The timer is never
            // restarted by more typing, so long bursts still progress.
            if text.utf8.contains(where: { $0 < 32 || $0 == 127 }) {
                flushInput()
            } else if inputTimer == nil {
                inputTimer = Task { [weak self] in
                    do { try await Task.sleep(for: .milliseconds(65)) } catch { return }
                    self?.flushInput()
                }
            }
            return
        }
        if op != "poll" {
            flushInput()
        }
        dispatch(op, fields)
    }

    private func flushInput() {
        inputTimer?.cancel()
        inputTimer = nil
        guard let bytes = input.take(for: state.active), state.terminalReady else { return }
        dispatch("write", ["expected": state.active, "text": bytes])
    }

    private func dispatch(_ op: String, _ fields: [String: Any]) {
        if op == "poll", pendingPoll {
            return
        }
        if op == "write", !state.terminalReady {
            return
        }
        var command = fields
        command["op"] = op
        if receivedSnapshot && ["poll", "write", "resize", "network_change"].contains(op) {
            command["if_revision"] = state.revision
        }
        switch op {
        case "draft", "send", "write", "close", "interrupt", "toggle_view", "rename",
             "resize", "recipient", "approve", "split", "configure":
            // Bind delayed UI actions to the pane actually shown to the user.
            command["expected"] = fields["expected"] ?? state.active
            if op == "send" || op == "draft" {
                command["expected_recipient"] = state.recipient
            }
        default: break
        }
        guard JSONSerialization.isValidJSONObject(command),
              let data = try? JSONSerialization.data(withJSONObject: command)
        else {
            failure = MobileFailure.invalidReply.localized
            return
        }
        // The bridge serializes work, but a second tap can arrive before its first snapshot.
        let changesConnection: Bool
        switch op {
        case "pair", "confirm_relay", "disconnect", "forget", "reconnect",
             "renew_relay", "import_relay", "clear_relay":
            guard !connectionPending else { return }
            connectionPending = true
            changesConnection = true
        default:
            changesConnection = false
        }
        sequence &+= 1
        let token = sequence
        if op == "draft", let text = fields["text"] as? String {
            lastEdit = token
            state.draft = text
        }
        if op == "prefs", let payload = fields["prefs"],
           let encoded = try? JSONSerialization.data(withJSONObject: payload)
        {
            let decoder = JSONDecoder()
            decoder.keyDecodingStrategy = .convertFromSnakeCase
            if let prefs = try? decoder.decode(MobilePreferences.self, from: encoded) {
                lastPrefs = token
                state.prefs = prefs
            }
        }
        if op == "poll" {
            pendingPoll = true
        }
        queue.async { [weak self, engine] in
            let result = Result { try engine.execute(data, op: op) }
            DispatchQueue.main.async { [weak self] in
                guard let self else { return }
                defer { if changesConnection { self.connectionPending = false } }
                if op == "poll" {
                    self.pendingPoll = false
                }
                switch result {
                case let .success(response):
                    // The next wake can change without any display changes.
                    self.linkWakeMs = response.linkWakeMs
                    defer { self.schedule() }
                    guard var next = response.state else { return }
                    self.receivedSnapshot = true
                    if self.lastEdit > token, self.state.active == next.active {
                        next.draft = self.state.draft
                    }
                    if self.lastPrefs > token {
                        next.prefs = self.state.prefs
                    }
                    if next.active != self.state.active || !next.terminalReady {
                        self.inputTimer?.cancel()
                        self.inputTimer = nil
                        self.input = TerminalBurst()
                    }
                    if next != self.state { self.state = next }
                    self.updateNetworkMonitor()
                case let .failure(error):
                    if case MobileFailure.keychain = error {
                        // Never leave an authorized workspace visible if key removal
                        // fails while the device locks. Engine retries on activation.
                        let prefs = self.state.prefs
                        self.state = MobileState(prefs: prefs)
                        self.updateNetworkMonitor()
                        self.receivedSnapshot = false
                        self.linkWakeMs = nil
                    }
                    if self.state.connection == "loading" { self.state = MobileState() }
                    self.failure = ((error as? MobileFailure) ?? .initialization).localized
                }
            }
        }
    }
}
