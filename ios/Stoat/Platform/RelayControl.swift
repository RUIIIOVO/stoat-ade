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
    @State private var editing = false
    @State private var importing = false
    @State private var updating = false
    @State private var loading = false
    private var state: MobileState {
        store.state
    }

    private var canChange: Bool {
        ["unpaired", "revoked", "relay_confirmation"].contains(state.connection)
    }

    @ViewBuilder private var relayActions: some View {
        Button(state.canRenewRelay ? state.t("更新令牌", "Update token") : state.t("填写中继设置", "Set up relay")) {
            updating = state.canRenewRelay
            editing = true
        }.frame(minHeight: Spacing.hit).accessibilityIdentifier("relay.edit")
        Button(state.t("导入 JSON", "Import JSON")) {
            updating = state.canRenewRelay
            importing = true
        }.frame(minHeight: Spacing.hit).foregroundStyle(Ink.muted).accessibilityIdentifier("relay.import")
        if loading { ProgressView() }
    }

    var body: some View {
        VStack(spacing: Spacing.detailGap) {
            if let address = RelayFile.displayAddress(state.relayUrl) {
                HStack(spacing: Spacing.controlGap) {
                    StoatIcon("server", size: 18)
                    Text(verbatim: address).stoatFont(13).lineLimit(2)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .accessibilityIdentifier("relay.url")
                    if canChange {
                        Button(state.t("清除", "Clear")) { store.call("clear_relay") }
                            .frame(minWidth: 44, minHeight: Spacing.hit)
                            .accessibilityIdentifier("relay.clear")
                    }
                }
                .padding(.horizontal, Spacing.itemGap).frame(minHeight: Spacing.hit)
                .background(Ink.panel, in: .rect(cornerRadius: 12))
            }
            if canChange || state.canRenewRelay {
                ViewThatFits(in: .horizontal) {
                    HStack(spacing: Spacing.blockGap) { relayActions }.fixedSize()
                    VStack(spacing: Spacing.detailGap) { relayActions }
                }
                .buttonStyle(.plain).foregroundStyle(Ink.accent).stoatFont(14, .medium)
                .disabled(loading || state.busy)
            }
        }
        .sheet(isPresented: $editing) {
            RelayEditor(address: state.relayTarget.isEmpty ? state.relayUrl : state.relayTarget, updating: updating)
        }
        .fileImporter(isPresented: $importing, allowedContentTypes: [.json]) { result in
            Task { @MainActor in
                loading = true
                defer { loading = false }
                do {
                    let url = try result.get()
                    let content = try await Task.detached(priority: .userInitiated) {
                        try RelayFile.read(url)
                    }.value
                    guard updating ? state.canRenewRelay : canChange else { return }
                    store.call(updating ? "renew_relay" : "import_relay", ["config": content])
                } catch {
                    guard (error as NSError).code != NSUserCancelledError else { return }
                    store.failure = state.t("无法读取中继配置。请选择不超过 8 KB 的 JSON 文件。",
                                            "Choose a readable relay configuration in JSON format, up to 8 KB.")
                }
            }
        }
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
                Text(state.t("电脑指定的中继", "Relay requested by the computer"))
                    .stoatFont(13).foregroundStyle(Ink.muted)
                Text(verbatim: RelayFile.displayAddress(state.relayTarget) ?? "—")
                    .stoatFont(16, .semibold)
                    .accessibilityIdentifier("relay.target")
                RelayControl()
                if !state.relayUrl.isEmpty, state.relayTarget != state.relayUrl {
                    Text(state.t("地址不一致。请核对中继配置。", "The relay addresses do not match."))
                        .stoatFont(13).foregroundStyle(Ink.error)
                }
            }
            Button(state.t("继续连接", "Continue")) { store.call("confirm_relay") }
                .buttonStyle(PrimaryButton(large: true))
                .accessibilityIdentifier("relay.confirm")
                .disabled(state.busy || (!state.relayTarget.isEmpty &&
                        (RelayFile.displayAddress(state.relayTarget) == nil || state.relayTarget != state.relayUrl)))
            Button(state.t("取消", "Cancel")) { store.call("forget") }
                .frame(minHeight: Spacing.hit)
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
