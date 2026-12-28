import SwiftUI

@main
struct StoatApp: App {
    @StateObject private var store = MobileStore()
    @Environment(\.scenePhase) private var phase

    var body: some Scene {
        WindowGroup {
            WorkspaceView()
                .environmentObject(store)
                .environment(\.locale, Locale(identifier: store.state.prefs.chinese ? "zh-Hans" : "en"))
                .preferredColorScheme(store.scheme)
                .overlay {
                    if phase != .active {
                        Color(uiColor: .systemBackground)
                            .ignoresSafeArea()
                            .overlay(StoatIcon("stoat", size: 56))
                            .allowsHitTesting(false)
                    }
                }
                .onChange(of: phase, initial: true) { _, phase in store.scene(phase) }
                .alert("Stoat", isPresented: Binding(
                    get: { store.failure != nil || !store.state.error.isEmpty },
                    set: { visible in
                        if !visible {
                            store.failure = nil
                            if !store.state.error.isEmpty {
                                store.call("clear_error")
                            }
                        }
                    }
                )) {
                    Button("OK", role: .cancel) {}
                } message: {
                    Text(store.failure ?? store.state.error)
                }
        }
    }
}

struct StoatIcon: View {
    let name: String
    let size: CGFloat
    init(_ name: String, size: CGFloat = 20) {
        self.name = name
        self.size = size
    }

    var body: some View {
        Image("stoat-" + name)
            .renderingMode(["stoat", "pi-active"].contains(name) ? .original : .template)
            .resizable()
            .scaledToFit()
            .frame(width: size, height: size)
            .accessibilityHidden(true)
    }
}
