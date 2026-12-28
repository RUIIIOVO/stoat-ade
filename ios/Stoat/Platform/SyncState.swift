import Foundation

/// A projection of stoat_link::sync::View. Only presentation fields are
/// decodable here. File exports and the engine checkpoint use separate paths.
struct SyncState: Decodable, Equatable {
    let epoch: UInt64
    let status: String
    let automatic, pendingLocal: Bool
    var revision, syncedAt: UInt64?
    var wakeMs: Int?
    var review: SyncReview?
    var history: SyncHistory?

    var busy: Bool { status == "checking" || status == "uploading" }
    var blocksFile: Bool { busy || review != nil || history != nil }
}

struct SyncReview: Decodable, Equatable, Identifiable {
    let id: UInt64
    let reason: String
    let revision: UInt64
    let historyRevision: UInt64?
    let changes, cloudChanges: [SyncChange]
    let canConfirm: Bool
}

struct SyncChange: Decodable, Equatable, Identifiable {
    let field, title, local, cloud: String
    let choice: String?
    let conflict: Bool
    var id: String { field }
}

struct SyncHistory: Decodable, Equatable {
    let status: String
    var id, currentRevision: UInt64?
    var enabled: Bool?
    var versions: [SyncVersion]?
    var error: String?
}

struct SyncVersion: Decodable, Equatable, Identifiable {
    let revision: UInt64
    let archivedAt, expiresAt: UInt64
    var id: UInt64 { revision }
}

extension MobileState {
    /// Wake for an operation in progress or its next deadline. An idle
    /// signed-out workspace with no terminal connection needs no polling.
    func nextDelay(now: TimeInterval, linkWakeMs: Int? = nil) -> Duration? {
        var delays: [Duration] = []
        if let ms = cloud?.wakeMs { delays.append(.milliseconds(max(50, ms))) }
        if account?.busy == true { delays.append(.milliseconds(250)) }
        if account?.retry == true { delays.append(.seconds(5)) }
        if syncSignedIn == true, let expires = account?.expiresAt {
            delays.append(.seconds(max(60, Double(expires) - now + 1)))
        }
        if let linkWakeMs {
            if linkWakeMs > 0 { delays.append(.milliseconds(linkWakeMs)) }
        } else if connection == "connected" && terminal {
            delays.append(.milliseconds(120))
        } else if busy || ["connecting", "pairing", "connected"].contains(connection) {
            delays.append(.milliseconds(350))
        } else if connection == "offline" {
            delays.append(.seconds(2))
        }
        return delays.min()
    }
}
