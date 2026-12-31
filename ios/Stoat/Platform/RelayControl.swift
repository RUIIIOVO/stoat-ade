import SwiftUI
import UniformTypeIdentifiers

enum RelayFile {
    enum Failure: Error { case invalid }

    /// A document provider can block while fetching a file. Keep that work
    /// off the UI thread. Only Rust parses and validates the credentials.
    static func read(_ url: URL) throws -> String {
        guard url.isFileURL else { throw Failure.invalid }
        let granted = url.startAccessingSecurityScopedResource()
        defer {
            if granted {
                url.stopAccessingSecurityScopedResource()
            }
        }
        var url = url
        url.removeAllCachedResourceValues()
        let info = try url.resourceValues(forKeys: [.fileSizeKey, .isRegularFileKey, .isSymbolicLinkKey])
        guard info.isRegularFile == true, info.isSymbolicLink != true,
              let size = info.fileSize, (1 ... 8192).contains(size) else { throw Failure.invalid }
        let file = try FileHandle(forReadingFrom: url)
        defer { try? file.close() }
        guard var bytes = try file.read(upToCount: 8193) else { throw Failure.invalid }
        defer { bytes.resetBytes(in: bytes.indices) }
        guard bytes.count == size, let text = String(data: bytes, encoding: .utf8) else {
            throw Failure.invalid
        }
        return text
    }

    // A nonisolated async call keeps provider I/O off the main actor in the caller's task.
    static func load(_ url: URL) async throws -> String {
        try Task.checkCancellation()
        return try read(url)
    }

    static func displayAddress(_ url: String) -> String? {
        guard let parts = URLComponents(string: url),
              parts.scheme == "https", let host = parts.percentEncodedHost, !host.isEmpty,
              parts.user == nil, parts.password == nil,
              parts.query == nil, parts.fragment == nil else { return nil }
        return "https://" + host + (parts.port.map { ":\($0)" } ?? "")
    }
}

struct RelayControl: View {
    @EnvironmentObject private var store: MobileStore
    @Environment(\.dynamicTypeSize) private var typeSize
    @State private var editor: Mode?
    @State private var importing = false
    @State private var file: URL?

    private enum Mode: String, Identifiable {
        case setup, renew
        var id: String { rawValue }
    }

    private var state: MobileState { store.state }
    private var mode: Mode? {
        if state.canRenewRelay { return .renew }
        return state.canSetRelay ? .setup : nil
    }

    var body: some View {
        let matched = !state.relayTarget.isEmpty && state.relayTarget == state.relayUrl
        VStack(spacing: Spacing.detailGap) {
            if let address = RelayFile.displayAddress(state.relayUrl) {
                let layout = typeSize.isAccessibilitySize
                    ? AnyLayout(VStackLayout(spacing: Spacing.detailGap))
                    : AnyLayout(HStackLayout(spacing: Spacing.controlGap))
                layout {
                    StoatIcon(matched ? "circle-check" : "server", size: 18)
                        .foregroundStyle(matched ? Ink.positive : Ink.muted)
                    Text(verbatim: address)
                        .font(StoatType.detail)
                        .multilineTextAlignment(.leading)
                        .fixedSize(horizontal: false, vertical: true)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .accessibilityIdentifier("relay.url")
                    if state.canSetRelay {
                        Button { store.call("clear_relay") } label: {
                            Text(state.t("清除", "Clear")).frame(minWidth: Spacing.hit, minHeight: Spacing.hit)
                        }
                        .accessibilityIdentifier("relay.clear")
                    }
                }
                .padding(.horizontal, Spacing.itemGap)
                .padding(.vertical, Spacing.detailGap)
                .frame(minHeight: Spacing.hit)
                .background(Ink.panel, in: .rect(cornerRadius: 12))
            }
            if let mode {
                ViewThatFits(in: .horizontal) {
                    HStack(spacing: Spacing.blockGap) { relayActions(mode) }.fixedSize()
                    VStack(spacing: Spacing.detailGap) { relayActions(mode) }
                }
                .buttonStyle(.plain).foregroundStyle(Ink.accent).font(StoatType.detail.weight(.medium))
            }
        }
        .disabled(state.busy || store.connectionPending || file != nil)
        .sheet(item: $editor) { mode in
            RelayEditor(address: state.relayTarget.isEmpty ? state.relayUrl : state.relayTarget,
                        updating: mode == .renew)
        }
        .fileImporter(isPresented: $importing, allowedContentTypes: [.json]) { result in
            do { file = try result.get() }
            catch {
                if (error as NSError).code != NSUserCancelledError { store.failure = state.relayFileError }
            }
        }
        .task(id: file) {
            guard let url = file else { return }
            await store.importRelay(from: url)
            if !Task.isCancelled { file = nil }
        }
        .onChange(of: mode) { _, _ in
            editor = nil
            importing = false
            file = nil
        }
    }

    @ViewBuilder private func relayActions(_ mode: Mode) -> some View {
        Button { editor = mode } label: {
            Text(mode == .renew ? state.t("更新令牌", "Update token") : state.t("手动填写", "Enter manually"))
                .frame(minHeight: Spacing.hit)
        }.accessibilityIdentifier("relay.edit")
        Button { importing = true } label: {
            HStack(spacing: Spacing.controlGap) {
                if file != nil { ProgressView().controlSize(.small) }
                Text(state.t("导入 JSON", "Import JSON"))
            }
            .frame(minHeight: Spacing.hit)
        }.foregroundStyle(Ink.muted).accessibilityIdentifier("relay.import")
    }
}

extension MobileState {
    var canSetRelay: Bool {
        connection == "unpaired" || connection == "revoked" || connection == "relay_confirmation"
    }

    var relayFileError: String {
        t("请选择可读取的中继 JSON 文件，最大 8 KB。", "Choose a readable relay JSON file up to 8 KB.")
    }
}

struct RelayConfirmation: View {
    @EnvironmentObject private var store: MobileStore
    private var state: MobileState {
        store.state
    }

    var body: some View {
        VStack(spacing: Spacing.itemGap) {
            if !state.relayTarget.isEmpty {
                let matched = state.relayTarget == state.relayUrl
                Text(matched ? state.t("中继地址一致", "Relay addresses match") : state.t("电脑指定的中继", "Requested relay"))
                    .font(StoatType.caption).foregroundStyle(Ink.muted)
                    .accessibilityIdentifier("relay.target")
                if !matched {
                    Text(verbatim: RelayFile.displayAddress(state.relayTarget) ?? state.t("地址无效", "Invalid address"))
                        .font(StoatType.action)
                        .fixedSize(horizontal: false, vertical: true)
                }
                RelayControl()
                if !state.relayUrl.isEmpty, !matched {
                    Text(state.t("地址不一致。请核对中继配置。", "The relay addresses do not match."))
                        .stoatFont(13).foregroundStyle(Ink.error)
                }
            }
            Button(state.t("继续连接", "Continue")) { store.call("confirm_relay") }
                .buttonStyle(PrimaryButton(large: true))
                .accessibilityIdentifier("relay.confirm")
                .disabled(state.busy || (!state.relayTarget.isEmpty &&
                        (RelayFile.displayAddress(state.relayTarget) == nil || state.relayTarget != state.relayUrl)))
            Button { store.call("disconnect") } label: {
                Text(state.t("取消", "Cancel")).frame(minWidth: Spacing.hit, minHeight: Spacing.hit)
            }
            .accessibilityIdentifier("relay.cancel")
        }
    }
}

private struct RelayEditor: View {
    @EnvironmentObject private var store: MobileStore
    @Environment(\.dismiss) private var dismiss
    @State var address: String
    let updating: Bool
    @State private var token = ""
    @State private var certificate = ""
    @State private var expiry = ""
    @State private var error = ""
    private var state: MobileState { store.state }

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    TextField("https://relay.example.com", text: $address)
                        .keyboardType(.URL).disabled(updating).accessibilityLabel(state.t("中继地址", "Relay URL"))
                    SecureField(state.t("访问令牌", "Access token"), text: $token)
                } footer: {
                    Text(state.t("请先核对中继地址，再输入为这台手机签发的令牌。",
                                 "Verify the relay URL before entering the token issued for this phone."))
                }
                DisclosureGroup(state.t("高级选项", "Advanced")) {
                    TextField(state.t("CA 证书（Base64 DER）", "CA certificate (Base64 DER)"), text: $certificate)
                    TextField(state.t("到期时间（Unix 秒）", "Expiry (Unix seconds)"), text: $expiry).keyboardType(.numberPad)
                }
                if !error.isEmpty { Text(error).foregroundStyle(Ink.error) }
            }
            .autocorrectionDisabled().textInputAutocapitalization(.never)
            .navigationTitle(state.t("自定义中继", "Custom relay"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button(state.t("取消", "Cancel")) { dismiss() }
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button(updating ? state.t("更新并连接", "Update and connect") : state.t("应用", "Apply"), action: apply)
                        .disabled(address.isEmpty || token.isEmpty || state.busy)
                }
            }
        }
    }

    private func apply() {
        let url = address.trimmingCharacters(in: .whitespacesAndNewlines)
        let access = token.trimmingCharacters(in: .whitespacesAndNewlines)
        var profile: [String: Any] = ["url": url, "token": access]
        if !certificate.isEmpty { profile["ca_der"] = certificate.trimmingCharacters(in: .whitespacesAndNewlines) }
        if !expiry.isEmpty {
            guard let seconds = UInt64(expiry) else {
                error = state.t("到期时间请填写 Unix 秒数。", "Use Unix seconds for the expiry.")
                return
            }
            profile["expires_at"] = seconds
        }
        guard let data = try? JSONSerialization.data(withJSONObject: profile),
              data.count <= 8192, let json = String(data: data, encoding: .utf8) else {
            error = state.t("配置过长，请检查证书。", "Profile too large. Check the certificate.")
            return
        }
        store.call(updating ? "renew_relay" : "import_relay", ["config": json])
        token = ""
        dismiss()
    }
}
