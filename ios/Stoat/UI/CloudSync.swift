import SwiftUI

private func syncDate(_ date: UInt64, _ state: MobileState) -> String {
    Date(timeIntervalSince1970: TimeInterval(date)).formatted(
        .dateTime.locale(Locale(identifier: state.prefs.chinese ? "zh-Hans" : "en"))
        .year().month().day().hour().minute()
    )
}

private func syncProblem(_ status: String, _ state: MobileState) -> String? {
    switch status {
    case "offline": state.t("连接失败，请检查网络。", "Check your network and try again.")
    case "limited": state.t("请求过于频繁，请稍后重试。", "Too many requests. Try again later.")
    case "invalid": state.t("配置格式不兼容，请先更新应用。", "These settings require a different app version.")
    case "expired": state.t("登录已过期，请重新登录。", "Sign in again to continue.")
    case "apply_failed": state.t("未能保存设置，请检查可用空间。", "Couldn’t save settings. Check available storage.")
    case "outdated", "recheck": state.t("版本已变化，请重新核对。", "The version changed. Check again.")
    default: nil
    }
}

struct CloudSyncCard: View {
    @EnvironmentObject private var store: MobileStore
    private var state: MobileState { store.state }
    private var localPreview: Bool { !(state.syncPreview ?? "").isEmpty || state.syncStatus == "selecting" }

    @ViewBuilder var body: some View {
        if let sync = state.cloud {
            content(sync)
                .accessibilityElement(children: .contain)
                .sheet(isPresented: Binding(
                    get: { sync.review != nil || sync.history != nil },
                    set: { if !$0 { close(sync) } }
                )) {
                    CloudSyncSheet()
                        .presentationDetents([.large])
                        .presentationDragIndicator(.visible)
                }
        } else {
            Text(state.t("登录后可同步语言、外观、终端显示和默认视图。", "Sign in to sync language, appearance, terminal display and default view."))
                .stoatFont().foregroundStyle(Ink.muted)
        }
    }

    private func close(_ sync: SyncState) {
        if let review = sync.review {
            store.sync(sync, "cancel", ["id": review.id])
        } else if sync.history != nil {
            store.sync(sync, "close_history")
        }
    }

    private func status(_ sync: SyncState) -> String {
        if let problem = syncProblem(sync.status, state) { return problem }
        if localPreview { return state.t("正在查看本地文件，同步已暂停。", "Sync paused during file review.") }
        switch sync.status {
        case "checking": return state.t("正在比较设置…", "Comparing settings…")
        case "uploading": return state.t("正在保存…", "Saving changes…")
        case "review": return state.t("有更改待确认", "Review pending changes")
        case "synced" where !sync.pendingLocal: return state.t("已同步", "Up to date")
        default: return sync.pendingLocal ? state.t("本机有待同步的更改", "Local changes pending") : state.t("尚未同步", "Not synced yet")
        }
    }

    @ViewBuilder private func content(_ sync: SyncState) -> some View {
        let problem = syncProblem(sync.status, state)
        let ready = !localPreview && !sync.blocksFile && state.account?.busy != true
        HStack(alignment: .center, spacing: Spacing.controlGap) {
            if sync.busy {
                ProgressView().controlSize(.small).frame(width: 20)
            } else {
                let synced = sync.status == "synced" && !localPreview && !sync.pendingLocal
                StoatIcon(problem != nil ? "circle-alert" : synced ? "circle-check" : "clock")
                    .foregroundStyle(problem != nil ? Ink.error : synced ? Ink.positive : Ink.muted)
            }
            VStack(alignment: .leading, spacing: Spacing.detailGap) {
                Text(status(sync)).stoatFont(15, .semibold).foregroundStyle(problem == nil ? Ink.text : Ink.error)
                if let time = sync.syncedAt, let revision = sync.revision {
                    Text(state.t("上次同步 ", "Last sync ") + syncDate(time, state) + " · v\(revision)")
                        .stoatFont(12).foregroundStyle(Ink.muted)
                } else {
                    Text(state.t("首次同步前会核对差异。", "Review differences before the first sync."))
                        .stoatFont(13).foregroundStyle(Ink.muted)
                }
            }
        }
        .frame(minHeight: Spacing.menuRow)
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("sync.status")
        Button { store.sync(sync, "sync") } label: {
            Text(problem == nil ? state.t("立即同步", "Sync now") : state.t("重试同步", "Retry sync"))
                .stoatFont(15, .semibold).frame(maxWidth: .infinity, minHeight: 32)
        }
        .buttonStyle(.borderedProminent).disabled(!ready).accessibilityIdentifier("sync.now")
        Toggle(isOn: Binding(
            get: { sync.automatic },
            set: { store.sync(sync, "automatic", ["enabled": $0]) }
        )) {
            Text(state.t("自动同步", "Automatic sync")).stoatFont()
        }
        .frame(minHeight: Spacing.hit).disabled(!ready).accessibilityIdentifier("sync.auto")
        Text(state.t("仅在前台同步。快捷键留在原设备，冲突时由你选择。",
                     "Runs only in the foreground. Desktop shortcuts stay unchanged. You resolve conflicts."))
            .stoatFont(13).foregroundStyle(Ink.muted)
        Divider()
        Button { store.sync(sync, "history") } label: {
            HStack {
                StoatIcon("history", size: 18).foregroundStyle(Ink.muted)
                Text(state.t("历史版本", "Version history")).stoatFont()
                Spacer()
                StoatIcon("chevron-right", size: 16).foregroundStyle(Ink.muted)
            }.frame(minHeight: Spacing.hit).contentShape(Rectangle())
        }
        .buttonStyle(.plain).disabled(!ready).accessibilityIdentifier("sync.history")
    }
}

private struct CloudSyncSheet: View {
    @EnvironmentObject private var store: MobileStore
    private var state: MobileState { store.state }

    @ViewBuilder var body: some View {
        if let sync = state.cloud {
            VStack(spacing: 0) {
                HStack {
                    Text(sync.review == nil ? state.t("历史版本", "Version history") : state.t("核对设置", "Review settings"))
                        .stoatFont(18, .semibold).accessibilityAddTraits(.isHeader)
                    Spacer()
                    if let review = sync.review {
                        Button(state.t("取消", "Cancel")) { store.sync(sync, "cancel", ["id": review.id]) }
                            .frame(minHeight: Spacing.hit).accessibilityIdentifier("sync.cancel")
                    } else {
                        Button(state.t("关闭", "Close")) { store.sync(sync, "close_history") }
                            .frame(minHeight: Spacing.hit).disabled(sync.history?.status == "updating")
                    }
                }
                .frame(minHeight: Spacing.bar).padding(.horizontal, Spacing.blockGap)
                Divider()
                ScrollView {
                    VStack(alignment: .leading, spacing: Spacing.blockGap) {
                        if let history = sync.history {
                            HistoryContent(history: history, send: send)
                        } else if let review = sync.review {
                            ReviewContent(review: review, prefs: state.prefs, send: send)
                        }
                    }
                    .frame(maxWidth: Spacing.settingsWidth, alignment: .leading)
                    .frame(maxWidth: .infinity)
                    .padding(Spacing.blockGap)
                }
                if let review = sync.review {
                    let title = review.reason == "restore" ? state.t("恢复为新版本", "Restore as new version") :
                        state.t("确认同步", "Confirm sync")
                    Divider()
                    Button { store.sync(sync, "confirm", ["id": review.id]) } label: {
                        Text(title).stoatFont(16, .semibold).frame(maxWidth: .infinity, minHeight: 34)
                    }
                    .buttonStyle(.borderedProminent).disabled(!review.canConfirm)
                    .accessibilityIdentifier("sync.confirm").padding(Spacing.blockGap)
                }
            }
            .padding(.top, Spacing.controlGap)
            .interactiveDismissDisabled(sync.history?.status == "updating")
        }
    }

    private func send(_ action: String, _ args: [String: Any]) {
        if let sync = state.cloud { store.sync(sync, action, args) }
    }
}

struct ReviewContent: View {
    let review: SyncReview
    let prefs: MobilePreferences
    let send: (String, [String: Any]) -> Void

    private var upload: Bool { review.reason == "first_upload" }
    private var other: String { review.historyRevision == nil ? prefs.t("云端", "Cloud") : prefs.t("历史", "Saved") }
    private var note: String {
        switch review.reason {
        case "first_upload": prefs.t("云端还没有设置。确认后将上传以下偏好。", "No cloud copy yet. Confirm to upload these settings.")
        case "restore": prefs.t("选择要从历史版本恢复的值。确认后会写入新版本，保留当前历史。", "Choose saved values to restore. Confirmation creates a new version.")
        case "changed": prefs.t("设置刚刚发生变化，请重新核对。", "Settings just changed. Review again.")
        case "conflict": prefs.t("同一项设置在两端都有更改。请选择要保留的值。", "Some settings changed on both devices. Choose which values to keep.")
        default: prefs.t("选择每项偏好要保留的值。确认后将同时更新本机和云端。", "Choose values to keep. Confirmation updates this device and the cloud.")
        }
    }

    var body: some View {
        Text(note).stoatFont().foregroundStyle(Ink.muted)
        if !upload {
            if let source = review.historyRevision {
                Text(prefs.t("历史版本 ", "Saved version ") + "v\(source)  ·  " + prefs.t("当前云端 ", "Cloud ") + "v\(review.revision)")
                    .stoatFont(13, .semibold)
            }
            if !review.changes.isEmpty {
                HStack(spacing: Spacing.controlGap) {
                    all("local", prefs.t("全选本机", "Use all local"))
                    all("cloud", review.historyRevision == nil ? prefs.t("全选云端", "Use all cloud") : prefs.t("全选历史", "Use all saved"))
                }.buttonStyle(.bordered)
            }
        }
        ForEach(review.changes) { item in
            VStack(alignment: .leading, spacing: Spacing.controlGap) {
                HStack {
                    Text(item.title).stoatFont(15, .semibold)
                    Spacer()
                    if item.conflict {
                        Text(prefs.t("冲突", "Conflict")).stoatFont(13, .semibold).foregroundStyle(Ink.error)
                    }
                    if upload { Text(item.local).stoatFont() }
                }
                if !upload {
                    HStack(alignment: .top, spacing: Spacing.controlGap) {
                        option(item, "local", prefs.t("本机", "Local"), item.local)
                        option(item, "cloud", other, item.cloud)
                    }
                }
            }
        }
        if review.historyRevision != nil {
            Divider()
            Text(prefs.t("云端将更改", "Cloud changes")).stoatFont(15, .semibold)
            if review.cloudChanges.isEmpty {
                Text(prefs.t("内容相同，仍会保存为新版本。", "Values match. A new version will still be saved."))
                    .stoatFont().foregroundStyle(Ink.muted)
            }
            ForEach(review.cloudChanges) { row in
                Text(row.title + "    " + row.local + " → " + row.cloud).stoatFont()
            }
        }
    }

    private func all(_ side: String, _ label: String) -> some View {
        Button { send("choose", ["id": review.id, "side": side]) } label: {
            Text(label).stoatFont(14, .medium).frame(maxWidth: .infinity, minHeight: 30)
        }.accessibilityIdentifier("sync.all." + side)
    }

    private func option(_ item: SyncChange, _ side: String, _ source: String, _ value: String) -> some View {
        let selected = item.choice == side
        return Button { send("choose", ["id": review.id, "field": item.field, "side": side]) } label: {
            VStack(alignment: .leading, spacing: Spacing.detailGap) {
                HStack {
                    Text(source).stoatFont(12).foregroundStyle(Ink.muted)
                    Spacer(minLength: Spacing.detailGap)
                    if selected { StoatIcon("check", size: 16).foregroundStyle(Ink.accent) }
                }.frame(minHeight: 16)
                Text(value).stoatFont(15, .medium)
            }
            .padding(Spacing.itemGap)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(selected ? Ink.selected : Ink.soft, in: .rect(cornerRadius: 10))
            .overlay(RoundedRectangle(cornerRadius: 10).stroke(selected ? Ink.accent : Ink.line))
        }
        .buttonStyle(.plain)
        .accessibilityLabel(item.title + " " + source + " " + value)
        .accessibilityAddTraits(selected ? .isSelected : [])
        .accessibilityIdentifier("sync." + item.field + "." + side)
    }
}

private struct HistoryContent: View {
    let history: SyncHistory
    let send: (String, [String: Any]) -> Void
    @EnvironmentObject private var store: MobileStore
    @State private var erase: UInt64?
    private var state: MobileState { store.state }

    @ViewBuilder var body: some View {
        switch history.status {
        case "ready":
            if let id = history.id {
                Text(state.t("开启后，美国节点只保存后续被替换的加密偏好，最多 20 个历史版本，每个最长保留 30 天。",
                             "When enabled, the US server retains up to 20 encrypted copies of replaced settings for up to 30 days. Only future changes are archived."))
                    .stoatFont().foregroundStyle(Ink.muted)
                if history.enabled != true {
                    Button(state.t("开启历史版本", "Enable history")) {
                        send("enable_history", ["id": id])
                    }.buttonStyle(.borderedProminent).accessibilityIdentifier("sync.history.enable")
                } else {
                    HStack {
                        Text(state.t("已开启", "Enabled")).stoatFont(15, .semibold)
                        Spacer()
                        Button(state.t("关闭并清除…", "Disable and erase…"), role: .destructive) { erase = id }
                            .frame(minHeight: Spacing.hit).accessibilityIdentifier("sync.history.erase")
                    }
                    .alert(state.t("关闭并清除历史版本？", "Disable and erase history?"),
                           isPresented: Binding(get: { erase != nil }, set: { if !$0 { erase = nil } }),
                           presenting: erase) { original in
                        Button(state.t("取消", "Cancel"), role: .cancel) {}
                        Button(state.t("确认清除", "Erase history"), role: .destructive) {
                            if id == original { send("erase_history", ["id": original]) }
                        }
                    } message: { _ in
                        Text(state.t("所有历史版本将永久删除，当前云端和本机设置不变。", "All past versions will be erased permanently. Your current cloud and local settings won’t change."))
                    }
                }
                Divider()
                if let current = history.currentRevision, current != 0 {
                    Text(state.t("当前云端 ", "Current cloud copy ") + "v\(current)").stoatFont(14, .semibold)
                }
                if history.enabled == true && (history.versions ?? []).isEmpty {
                    Text(state.t("还没有历史版本。下次更新时会保留旧版。", "No history yet. The next update will archive the previous version."))
                        .stoatFont().foregroundStyle(Ink.muted)
                }
                ForEach(history.versions ?? []) { version in
                    Button { send("preview", ["id": id, "revision": version.revision]) } label: {
                        HStack {
                            VStack(alignment: .leading, spacing: Spacing.detailGap) {
                                Text("v\(version.revision)  ·  " + syncDate(version.archivedAt, state)).stoatFont(15, .medium)
                                Text(state.t("到期 ", "Expires ") + syncDate(version.expiresAt, state))
                                    .stoatFont(12).foregroundStyle(Ink.muted)
                            }
                            Spacer()
                            StoatIcon("chevron-right", size: 16).foregroundStyle(Ink.muted)
                        }.frame(minHeight: Spacing.settingsRow).contentShape(Rectangle())
                    }
                    .buttonStyle(.plain).accessibilityIdentifier("sync.history.\(version.revision)")
                }
            }
        case "failed":
            Text(syncProblem(history.error ?? "", state) ?? state.t("加载失败", "Could not load history."))
            Button(state.t("重试", "Retry")) { send("history", [:]) }
        default:
            ProgressView(state.t("正在读取历史版本…", "Loading history…"))
                .frame(maxWidth: .infinity, minHeight: 120)
        }
    }
}
