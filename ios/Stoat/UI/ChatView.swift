import SwiftUI

struct ChatView: View {
    @EnvironmentObject private var store: MobileStore
    @Binding var sheet: WorkspaceSheet?
    let session: MobileSession
    @State private var editing = false
    @State private var pinned = true
    private var state: MobileState {
        store.state
    }

    init(session: MobileSession, sheet: Binding<WorkspaceSheet?>) {
        self.session = session
        _sheet = sheet
    }

    var body: some View {
        GeometryReader { space in
            VStack(spacing: 0) {
                if space.size.height > 184 {
                    history.frame(maxWidth: .infinity, maxHeight: .infinity)
                } else {
                    Spacer(minLength: 0)
                }
                if session.status == "waiting", space.size.height > 284 {
                    approval
                }
                composer(compact: space.size.height < 284)
                    .padding(.top, space.size.height < 184 ? 0 : Spacing.itemGap)
                    .padding(.bottom, editing ? Spacing.controlGap : Spacing.gutter)
            }
            .frame(maxWidth: 792)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottom)
        }
    }

    @ViewBuilder private var history: some View {
        if state.entries.isEmpty, session.status != "running" {
            VStack(spacing: Spacing.controlGap) {
                AgentMark(kind: session.kind, size: 36).padding(.bottom, Spacing.controlGap)
                Text(state.t("与 \(state.kindLabel(session.kind)) 开始对话", "Chat with \(state.kindLabel(session.kind))"))
                    .stoatFont(18, .semibold)
                Text([state.hostName(session.host), session.cwd].joined(separator: " · "))
                    .stoatFont().foregroundStyle(Ink.muted)
                    .lineLimit(2).truncationMode(.middle)
            }.multilineTextAlignment(.center).padding(.horizontal, Spacing.gutter)
        } else {
            GeometryReader { viewport in
                ScrollViewReader { proxy in
                    ScrollView {
                        LazyVStack(alignment: .leading, spacing: 0) {
                            let entries = state.entries
                            ForEach(Array(entries.enumerated()), id: \.offset) { index, entry in
                                message(entry).padding(.bottom, spacing(after: index, in: entries))
                            }
                            if session.status == "running" {
                                HStack(spacing: Spacing.controlGap) {
                                    ProgressView().controlSize(.small)
                                    Text(state.t("处理中", "Working")).stoatFont()
                                }.foregroundStyle(Ink.muted).padding(.top, Spacing.itemGap)
                            }
                            Color.clear.frame(height: 1).id("end")
                                .onGeometryChange(for: Bool.self) { marker in
                                    marker.frame(in: .scrollView).minY < viewport.size.height + 24
                                } action: { pinned = $0 }
                        }
                        .padding(.horizontal, Spacing.gutter).padding(.top, Spacing.dialogInset).padding(.bottom, Spacing.itemGap)
                    }
                    .scrollDismissesKeyboard(.interactively)
                    .onAppear { proxy.scrollTo("end", anchor: .bottom) }
                    .onChange(of: state.entries.count) { _, _ in
                        if pinned || state.entries.last?.role == "user" {
                            proxy.scrollTo("end", anchor: .bottom)
                        }
                    }
                    .onChange(of: state.entries.last) { _, _ in
                        if pinned {
                            proxy.scrollTo("end", anchor: .bottom)
                        }
                    }
                    .onChange(of: viewport.size.height) { _, _ in
                        if pinned || editing {
                            proxy.scrollTo("end", anchor: .bottom)
                        }
                    }
                    .overlay(alignment: .bottomTrailing) {
                        if !pinned {
                            ActionIcon("arrow-down", state.t("跳到最新消息", "Jump to latest"), "chat.latest") {
                                proxy.scrollTo("end", anchor: .bottom)
                            }
                            .background(Ink.surface, in: Circle()).shadow(color: .black.opacity(0.08), radius: 6, y: 2)
                            .padding(.trailing, Spacing.blockGap).padding(.bottom, Spacing.detailGap)
                        }
                    }
                }
            }
        }
    }

    private func spacing(after index: Int, in entries: [MobileEntry]) -> CGFloat {
        let entry = entries[index]
        let next = index + 1 < entries.count ? entries[index + 1].role : ""
        if next == "user" {
            return Spacing.turnGap
        }
        if entry.role == "tool" {
            return Spacing.detailGap
        }
        if ["tool", "file", "thinking"].contains(next) {
            return Spacing.detailGap
        }
        return entry.role == "user" ? Spacing.replyGap : Spacing.itemGap
    }

    @ViewBuilder private func message(_ item: MobileEntry) -> some View {
        switch item.role {
        case "user":
            HStack(spacing: 0) {
                Spacer(minLength: Spacing.sectionGap)
                Text(verbatim: item.text).stoatFont(CGFloat(state.prefs.chatSize))
                    .lineSpacing(CGFloat(state.prefs.chatSize) * 0.3)
                    .fixedSize(horizontal: false, vertical: true).textSelection(.enabled)
                    .padding(.horizontal, Spacing.bubbleInset).padding(.vertical, Spacing.bubbleVertical)
                    .background(Ink.message, in: .rect(cornerRadius: 16))
            }
        case "file", "tool", "thinking":
            ChatDetail(item: item).id(item.text)
        case "reply":
            VStack(alignment: .leading, spacing: 0) {
                ChatMarkdown(text: item.text, points: CGFloat(state.prefs.chatSize)).equatable()
                CopyText(text: item.text, title: state.t("复制回复", "Copy reply")).padding(.leading, -Spacing.itemGap)
            }
        default:
            EmptyView()
        }
    }

    private var approval: some View {
        HStack(spacing: Spacing.controlGap) {
            StoatIcon("circle-alert", size: 16).foregroundStyle(Ink.waiting)
            Text(state.t("等待确认，请从顶部切换到终端。", "Waiting for input. Use the terminal button in the top bar."))
                .stoatFont(13)
        }
        .foregroundStyle(Ink.muted).padding(.horizontal, Spacing.gutter)
    }

    private var recipient: MobileSession? {
        state.sessions.first { $0.id == state.recipient }
    }

    private var isRunning: Bool {
        session.status == "running" && state.recipient.isEmpty
    }

    private var canSend: Bool {
        let target = state.recipient.isEmpty ? session : recipient
        guard let target else { return false }
        return target.online && !state.busy && !["running", "waiting"].contains(target.status)
            && target.kind != "terminal" && !state.draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    private func send() {
        guard canSend, store.state.active == session.id else { return }
        store.call("send", ["text": state.draft])
    }

    private func composer(compact: Bool) -> some View {
        let recipientMode = !state.recipient.isEmpty
        let placeholder = recipientMode ? state.t("输入要转发的消息", "Write a message")
            : state.t("发消息给 ", "Message ") + state.kindLabel(session.kind)
        let draft = Binding(get: { state.draft }, set: { text in
            if store.state.active == session.id {
                store.call("draft", ["text": text])
            }
        })
        return VStack(alignment: .leading, spacing: Spacing.composerRowGap - Spacing.detailGap) {
            if recipientMode {
                contact(compact: compact)
            }
            DraftEditor(text: draft, editing: $editing, fontSize: CGFloat(state.prefs.chatSize),
                        hint: placeholder, maxLines: compact ? 2 : 5, sendOnEnter: state.prefs.sendOnEnter,
                        onSend: send)
                .frame(minHeight: Spacing.composerLine + 2 * Spacing.detailGap)
                .padding(.horizontal, Spacing.composerTextInset - Spacing.composerInset)
            HStack(spacing: Spacing.composerToolGap) {
                ActionIcon("plus", state.t("发送给智能体", "Send to agent"), "session.recipient") {
                    sheet = .recipient(session.id)
                }
                .background {
                    RoundedRectangle(cornerRadius: Spacing.composerControlRadius).fill(Ink.muted.opacity(0.08))
                        .frame(width: Spacing.sendFace, height: Spacing.sendFace)
                }
                if !recipientMode, let choices = state.choices, !choices.models.isEmpty {
                    ModelControls(choices: choices, session: session)
                        .disabled(isRunning || state.busy || session.status == "waiting")
                }
                Spacer(minLength: 0)
                if editing {
                    ActionIcon("chevron-down", state.t("收起键盘", "Hide keyboard"), "chat.hideKeyboard", size: 16) {
                        editing = false
                    }
                }
                Button {
                    if isRunning {
                        store.call("interrupt", ["expected": session.id])
                    } else {
                        send()
                    }
                } label: {
                    ZStack {
                        RoundedRectangle(cornerRadius: Spacing.composerControlRadius).fill(isRunning ? Ink.text : (canSend ? Ink.accent : Ink.muted.opacity(0.14)))
                            .frame(width: Spacing.sendFace, height: Spacing.sendFace)
                        StoatIcon(isRunning ? "stop" : "arrow-up", size: isRunning ? 16 : 20)
                            .foregroundStyle(isRunning || canSend ? Ink.canvas : Ink.muted)
                    }.frame(width: Spacing.hit, height: Spacing.hit).contentShape(Rectangle())
                }
                .buttonStyle(SendStyle()).disabled(!isRunning && !canSend)
                .accessibilityLabel(isRunning ? state.t("停止", "Stop") : state.t("发送", "Send"))
                .accessibilityIdentifier(isRunning ? "session.interrupt" : "session.send")
            }
        }
        .padding(.top, recipientMode ? Spacing.composerInset : Spacing.itemGap)
        .padding([.horizontal, .bottom], Spacing.composerInset)
        .background(Ink.surface, in: .rect(cornerRadius: Spacing.composerRadius))
        .overlay { RoundedRectangle(cornerRadius: Spacing.composerRadius).strokeBorder(
            editing ? Ink.accent.opacity(0.6) : Ink.outline,
            lineWidth: 1
        ) }
        .shadow(color: .black.opacity(0.04), radius: 6, y: 2)
        .padding(.horizontal, Spacing.gutter)
    }

    private func contact(compact: Bool) -> some View {
        HStack(spacing: 0) {
            Button { sheet = .recipient(session.id) } label: {
                HStack(spacing: Spacing.controlGap) {
                    StoatIcon("at-sign", size: 16)
                    VStack(alignment: .leading, spacing: Spacing.detailGap) {
                        Text(recipient.map(state.friendlyTitle) ?? state.t("收件人已离线", "Recipient unavailable"))
                            .stoatFont(14, .medium).lineLimit(1).truncationMode(.middle)
                        if let recipient,!compact {
                            Text(state.context(recipient)).stoatFont(12).foregroundStyle(Ink.muted).lineLimit(1).truncationMode(.middle)
                        }
                    }
                    StoatIcon("chevron-down", size: 14)
                }.padding(.leading, Spacing.itemGap).frame(minHeight: Spacing.hit).contentShape(Rectangle())
            }.buttonStyle(.plain).foregroundStyle(Ink.accent)
            ActionIcon("x", state.t("移除收件人", "Remove recipient"), "recipient.remove", size: 16) {
                store.call("recipient", ["id": "", "expected": session.id])
            }
        }
        .padding(.vertical, compact ? 0 : Spacing.detailGap)
        .background(Ink.selected, in: .rect(cornerRadius: Spacing.composerControlRadius))
    }
}

private struct SendStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label.opacity(configuration.isPressed ? 0.8 : 1)
    }
}

private struct ModelControls: View {
    @EnvironmentObject private var store: MobileStore
    let choices: AgentChoices
    let session: MobileSession

    private var state: MobileState { store.state }

    private func apply(_ model: AgentModel, _ effort: String) {
        guard state.active == session.id, !state.terminal, state.choices == choices,
              !state.busy, !["waiting", "running"].contains(state.current?.status ?? ""),
              model.id != choices.model || effort != choices.effort else { return }
        store.call("configure", ["model": model.id, "effort": effort, "expected": session.id])
    }

    private func effortLabel(_ value: String) -> String {
        switch value {
        case "none", "off": state.t("关闭", "Off")
        case "minimal": state.t("最低", "Minimal")
        case "low": state.t("低", "Low")
        case "medium": state.t("中等", "Medium")
        case "high": state.t("高", "High")
        case "xhigh": state.t("很高", "Extra high")
        case "ultra": state.t("超高", "Ultra")
        case "persistent": state.t("持续", "Persistent")
        case "max": state.t("最高", "Max")
        case "": state.t("推理强度", "Reasoning")
        default: value
        }
    }

    var body: some View {
        HStack(spacing: Spacing.detailGap) {
            ComposerPicker(title: state.t("模型", "Model"), selection: choices.model,
                           options: choices.models.map { ($0.id, $0.label) }) { id in
                if let model = choices.models.first(where: { $0.id == id }) {
                    apply(model, model.compatibleEffort(choices.effort))
                }
            }
            .accessibilityIdentifier("session.model")
            if let model = choices.selected, !model.efforts.isEmpty {
                Rectangle().fill(Ink.line).frame(width: 1, height: Spacing.blockGap)
                ComposerPicker(title: state.t("推理强度", "Reasoning effort"), selection: choices.effort,
                               options: model.efforts.map { ($0, effortLabel($0)) }) { apply(model, $0) }
                    .accessibilityIdentifier("session.effort")
                    .layoutPriority(1)
            }
        }
    }
}

private struct ComposerPicker: View {
    let title: String
    let selection: String
    let options: [(id: String, label: String)]
    let choose: (String) -> Void
    @State private var expanded = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.isEnabled) private var enabled

    var body: some View {
        let label = options.first { $0.id == selection }?.label ?? title
        Button { expanded.toggle() } label: {
            HStack(spacing: Spacing.detailGap) {
                Text(label).stoatFont(13, .medium).lineLimit(1).truncationMode(.middle)
                    .foregroundStyle(expanded ? Ink.accent : Ink.text)
                StoatIcon("chevron-down", size: 12)
                    .foregroundStyle(expanded ? Ink.accent : Ink.muted)
                    .rotationEffect(.degrees(expanded ? 180 : 0))
                    .animation(reduceMotion ? nil : .easeOut(duration: 0.12), value: expanded)
            }
            .padding(.horizontal, Spacing.detailGap)
            .frame(minHeight: Spacing.sendFace)
            .background(expanded ? Ink.selected : Color.clear, in: .rect(cornerRadius: Spacing.composerControlRadius))
            .frame(minHeight: Spacing.hit).contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(title).accessibilityValue(label)
        .onChange(of: enabled) { if !enabled { expanded = false } }
        .popover(isPresented: $expanded, arrowEdge: .bottom) {
            VStack(alignment: .leading, spacing: 0) {
                Text(title).stoatFont(12).foregroundStyle(Ink.muted)
                    .padding(.horizontal, Spacing.itemGap).frame(height: Spacing.sectionGap)
                ScrollView {
                    VStack(spacing: 0) {
                        ForEach(options, id: \.id) { option in
                            Button {
                                expanded = false
                                if option.id != selection { choose(option.id) }
                            } label: {
                                HStack(spacing: Spacing.controlGap) {
                                    Text(option.label).stoatFont(14).multilineTextAlignment(.leading)
                                    Spacer(minLength: 0)
                                    if option.id == selection { StoatIcon("check", size: 16) }
                                }
                                .foregroundStyle(option.id == selection ? Ink.accent : Ink.text)
                                .padding(.horizontal, Spacing.itemGap).frame(minHeight: Spacing.hit)
                                .contentShape(Rectangle())
                            }
                            .buttonStyle(.plain)
                            .accessibilityAddTraits(option.id == selection ? .isSelected : [])
                        }
                    }
                }
                .scrollBounceBehavior(.basedOnSize)
                .frame(maxHeight: CGFloat(min(options.count, 7)) * Spacing.hit)
            }
            .frame(width: 232)
            .padding(Spacing.menuInset)
            .presentationCompactAdaptation(.popover)
        }
    }
}

private struct ChatDetail: View {
    @EnvironmentObject private var store: MobileStore
    let item: MobileEntry
    @State private var expanded = false

    var body: some View {
        let file = item.role == "file"
        let thinking = item.role == "thinking"
        let detail = item.expandedText
        VStack(alignment: .leading, spacing: 0) {
            Button { expanded.toggle() } label: {
                HStack(spacing: Spacing.controlGap) {
                    StoatIcon(thinking ? "sparkles" : file ? "file-code" : "code", size: 16)
                    if thinking {
                        Text(store.state.t("思考摘要", "Reasoning summary")).stoatFont(13, .medium)
                    } else {
                        Text(verbatim: item.text)
                            .font(.custom("JetBrainsMono-Regular", size: 12, relativeTo: .caption))
                            .lineLimit(expanded ? nil : 2).truncationMode(.middle)
                    }
                    if file {
                        if let added = item.added, added > 0 {
                            Text("+\(added)").stoatFont(12).monospacedDigit().foregroundStyle(Ink.positive)
                        }
                        if let removed = item.removed, removed > 0 {
                            Text("−\(removed)").stoatFont(12).monospacedDigit().foregroundStyle(Ink.error)
                        }
                    }
                    if !detail.isEmpty {
                        StoatIcon(expanded ? "chevron-down" : "chevron-right", size: 12)
                    }
                }
                .foregroundStyle(Ink.muted)
                .padding(.horizontal, file ? 8 : 0).padding(.vertical, Spacing.detailGap)
                .background(file ? Ink.panel : .clear, in: .rect(cornerRadius: 8))
                .frame(minHeight: Spacing.hit).contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityIdentifier("chat." + item.role)
            .disabled(detail.isEmpty)
            if expanded, !detail.isEmpty {
                Group {
                    if thinking {
                        ChatMarkdown(text: detail, points: 14).equatable()
                    } else {
                        CodeBlock(code: detail, language: file ? "diff" : "", isDiff: file)
                    }
                }
                .padding(.bottom, Spacing.itemGap)
            }
        }
    }
}

/// Use a UIKit-backed editor so the IME can finish a marked composition
/// before the Send key is interpreted. Never rewrite text on state-only polls.
private struct DraftEditor: UIViewRepresentable {
    @Binding var text: String
    @Binding var editing: Bool
    let fontSize: CGFloat
    let hint: String
    let maxLines: Int
    let sendOnEnter: Bool
    let onSend: () -> Void
    @Environment(\.dynamicTypeSize) private var typeSize

    final class Editor: UITextView {
        let placeholder = UILabel()
        override func layoutSubviews() {
            super.layoutSubviews()
            let height = font?.lineHeight ?? 20
            placeholder.frame = CGRect(x: 0, y: textContainerInset.top, width: bounds.width, height: height)
        }
    }

    final class Coordinator: NSObject, UITextViewDelegate {
        var parent: DraftEditor
        init(_ parent: DraftEditor) {
            self.parent = parent
        }

        func textViewDidChange(_ field: UITextView) {
            (field as? Editor)?.placeholder.isHidden = !field.text.isEmpty
            guard field.markedTextRange == nil else { return }
            parent.text = field.text
            field.invalidateIntrinsicContentSize()
        }

        func textViewDidBeginEditing(_: UITextView) {
            parent.editing = true
        }

        func textViewDidEndEditing(_: UITextView) {
            parent.editing = false
        }

        func textView(_ textView: UITextView, shouldChangeTextIn _: NSRange, replacementText text: String) -> Bool {
            if text == "\n", parent.sendOnEnter, textView.markedTextRange == nil {
                parent.onSend()
                return false
            }
            return true
        }
    }

    func makeCoordinator() -> Coordinator {
        Coordinator(self)
    }

    func makeUIView(context: Context) -> Editor {
        let view = Editor()
        view.delegate = context.coordinator
        view.backgroundColor = .clear
        view.textColor = UIColor(Ink.text)
        view.textContainer.lineFragmentPadding = 0
        view.textContainerInset = UIEdgeInsets(top: Spacing.detailGap, left: 0, bottom: Spacing.detailGap, right: 0)
        view.placeholder.textColor = UIColor(Ink.muted)
        view.placeholder.isUserInteractionEnabled = false
        view.placeholder.isAccessibilityElement = false
        view.addSubview(view.placeholder)
        view.accessibilityIdentifier = "session.draft"
        return view
    }

    func updateUIView(_ field: Editor, context: Context) {
        context.coordinator.parent = self
        let font = UIFontMetrics(forTextStyle: .body).scaledFont(for: .systemFont(ofSize: fontSize))
        if field.font != font {
            field.font = font; field.placeholder.font = font
        }
        if field.markedTextRange == nil, field.text != text {
            field.text = text
            field.selectedTextRange = field.textRange(from: field.endOfDocument, to: field.endOfDocument)
        }
        field.placeholder.text = hint
        field.placeholder.isHidden = !field.text.isEmpty
        field.accessibilityLabel = hint
        field.returnKeyType = sendOnEnter ? .send : .default
        if !editing, field.isFirstResponder {
            field.resignFirstResponder()
        }
    }

    func sizeThatFits(_ proposal: ProposedViewSize, uiView: Editor, context _: Context) -> CGSize? {
        guard let width = proposal.width, width > 0 else { return nil }
        let height = uiView.sizeThatFits(CGSize(width: width, height: .greatestFiniteMagnitude)).height
        let inset = uiView.textContainerInset.top + uiView.textContainerInset.bottom
        let maxHeight = ceil((uiView.font?.lineHeight ?? Spacing.composerLine) * CGFloat(maxLines)) + inset
        return CGSize(width: width, height: min(max(Spacing.composerLine + inset, ceil(height)), maxHeight))
    }
}
