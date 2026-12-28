import SwiftUI
import UniformTypeIdentifiers

/// The only bytes we offer to Files and the share sheet are the document
/// produced by the Rust settings exporter, never the native UI or vault state.
struct SettingsFile: Transferable {
    static let filename = "stoat-settings.json"
    static let limit = 16 * 1024
    let json: String

    static var transferRepresentation: some TransferRepresentation {
        DataRepresentation(exportedContentType: .json) { document in
            Data(document.json.utf8)
        }
        .suggestedFileName(filename)
    }

    enum Failure: Error { case invalid }

    static func read(_ url: URL) throws -> String {
        guard url.isFileURL else { throw Failure.invalid }
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        var file = url
        file.removeAllCachedResourceValues()
        let info = try file.resourceValues(forKeys: [.isRegularFileKey, .isSymbolicLinkKey, .fileSizeKey])
        guard info.isRegularFile == true, info.isSymbolicLink != true,
              let size = info.fileSize, (1...limit).contains(size) else { throw Failure.invalid }
        let handle = try FileHandle(forReadingFrom: file)
        defer { try? handle.close() }
        guard var data = try handle.read(upToCount: limit + 1) else { throw Failure.invalid }
        defer { data.resetBytes(in: data.indices) }
        guard data.count == size, let json = String(data: data, encoding: .utf8) else {
            throw Failure.invalid
        }
        return json
    }
}

struct SettingsFiles: View {
    let state: MobileState
    let act: (String, String) -> Void
    @State private var importing = false
    @State private var exporting = false
    @State private var expanded = false
    @State private var pasted = ""
    @State private var reading: Task<Void, Never>?
    @State private var notice = ""
    @State private var failed = false
    private var status: String { state.syncStatus ?? "" }
    private var preview: String { state.syncPreview ?? "" }
    private var export: SettingsFile? {
        status == "export" && !preview.isEmpty ? SettingsFile(json: preview) : nil
    }

    var body: some View {
        VStack(alignment: .leading, spacing: Spacing.controlGap) {
            if let file = export {
                Text(SettingsFile.filename).stoatFont(15, .semibold)
                note
                ViewThatFits(in: .horizontal) {
                    HStack(spacing: Spacing.controlGap) { fileActions(file) }
                    VStack(alignment: .leading, spacing: Spacing.controlGap) { fileActions(file) }
                }
                HStack {
                    Button(state.t("复制 JSON", "Copy JSON")) {
                        UIPasteboard.general.string = file.json
                        report(state.t("已复制设置。", "Settings copied."))
                    }
                    Spacer()
                    Button(state.t("完成", "Done")) { close() }
                }
                .buttonStyle(.plain).foregroundStyle(Ink.accent).frame(minHeight: Spacing.hit)
            } else if !preview.isEmpty {
                Text(state.t("确认要替换的本机偏好", "Review changes to this device")).stoatFont(15, .semibold)
                Text(verbatim: preview).stoatFont(14).lineSpacing(Spacing.detailGap)
                note
                if status == "save_failed" {
                    Text(state.t("未能保存。原有偏好已保留。", "Couldn’t save. Your settings are unchanged."))
                        .stoatFont(14).foregroundStyle(Ink.error)
                }
                HStack {
                    Button(state.t("应用设置", "Apply settings")) { act("apply_file", preview) }
                        .buttonStyle(.borderedProminent).accessibilityIdentifier("settings.file.apply")
                    Button(state.t("取消", "Cancel")) { close() }
                        .accessibilityIdentifier("settings.file.cancel")
                }
            } else {
                note
                ViewThatFits(in: .horizontal) {
                    HStack(spacing: Spacing.controlGap) { chooseActions }
                    VStack(alignment: .leading, spacing: Spacing.controlGap) { chooseActions }
                }
                .disabled(reading != nil)
                if reading != nil { ProgressView() }
                DisclosureGroup(isExpanded: $expanded) {
                    TextField(state.t("粘贴设置 JSON", "Paste settings JSON"), text: $pasted, axis: .vertical)
                        .textInputAutocapitalization(.never).autocorrectionDisabled()
                        .lineLimit(2...4).textFieldStyle(.roundedBorder)
                        .accessibilityIdentifier("settings.file.text")
                    if pasted.utf8.count > SettingsFile.limit {
                        Text(state.t("配置不能超过 16 KiB。", "Settings must be 16 KiB or smaller."))
                            .foregroundStyle(Ink.error)
                    }
                    Button(state.t("预览导入", "Review import")) { review(pasted) }
                        .disabled(pasted.isEmpty || pasted.utf8.count > SettingsFile.limit)
                        .accessibilityIdentifier("settings.file.review")
                } label: {
                    Text(state.t("粘贴 JSON", "Paste JSON")).frame(minHeight: Spacing.hit)
                }
                .stoatFont(14).disabled(reading != nil)
                .onChange(of: expanded) { _, open in if !open { pasted = "" } }
            }
            if !notice.isEmpty { Text(notice).stoatFont(14).foregroundStyle(failed ? Ink.error : Ink.positive) }
        }
        .fileImporter(isPresented: $importing, allowedContentTypes: [.json], allowsMultipleSelection: false) { result in
            reading = Task { @MainActor in
                defer { reading = nil }
                do {
                    guard let url = try result.get().first else { throw SettingsFile.Failure.invalid }
                    let value = try await Task.detached(priority: .userInitiated) {
                        try SettingsFile.read(url)
                    }.value
                    guard !Task.isCancelled else { return }
                    review(value)
                } catch {
                    act("cancel_selection", "")
                    guard !Task.isCancelled, (error as NSError).code != NSUserCancelledError else { return }
                    report(state.t("无法读取。请选择不超过 16 KiB 的 UTF-8 JSON 文件。",
                                   "Choose a readable UTF-8 JSON file up to 16 KiB."), error: true)
                }
            }
        } onCancellation: {
            act("cancel_selection", "")
        }
        .fileExporter(isPresented: $exporting, item: export, contentTypes: [.json], defaultFilename: "stoat-settings") { result in
            switch result {
            case .success(let url):
                report(state.t("已保存文件 ", "Saved ") + url.lastPathComponent)
            case .failure(let error):
                if (error as NSError).code != NSUserCancelledError {
                    report(state.t("无法保存，请换一个位置。", "Couldn’t save. Choose another location."), error: true)
                }
            }
        }
        .onDisappear {
            if reading != nil { reading?.cancel(); act("cancel_selection", "") }
            pasted = ""
        }
    }

    private var note: some View {
        Text(state.t("仅包含语言、外观、终端显示和默认视图。主机、草稿、快捷键和凭据保留在原设备。",
                     "Includes language, appearance, terminal display and default view. Hosts, drafts, shortcuts and credentials stay on their devices."))
            .stoatFont(14).foregroundStyle(Ink.muted)
    }

    @ViewBuilder private var chooseActions: some View {
        Button(state.t("导入文件", "Import file")) { report(""); act("select_file", ""); importing = true }
            .accessibilityIdentifier("settings.file.import")
        Button(state.t("导出 JSON", "Export JSON")) { report(""); pasted = ""; act("export", "") }
    }

    @ViewBuilder private func fileActions(_ file: SettingsFile) -> some View {
        Button(state.t("存储到文件", "Save to Files")) { report(""); exporting = true }
            .buttonStyle(.borderedProminent).accessibilityIdentifier("settings.file.save")
        ShareLink(item: file, preview: SharePreview(SettingsFile.filename)) {
            Label(state.t("分享", "Share"), systemImage: "square.and.arrow.up")
        }
        .accessibilityIdentifier("settings.file.share")
    }

    private func review(_ text: String) {
        report("")
        pasted = ""
        expanded = false
        act("import", text)
    }

    private func close() {
        report("")
        act("cancel_file", preview)
    }

    private func report(_ text: String, error: Bool = false) {
        notice = text
        failed = error
    }
}
