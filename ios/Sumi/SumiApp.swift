import SwiftUI

@main
struct SumiApp: App {
    @State private var session = AppSession()
    var body: some Scene {
        WindowGroup {
            RootView().environment(session).tint(.sumiGreen)
        }
    }
}

struct RootView: View {
    @Environment(AppSession.self) private var session
    var body: some View {
        Group {
            if session.bootstrap != nil {
                TabView {
                    NavigationStack { TransactionsView() }
                        .tabItem { Label("交易", systemImage: "list.bullet.rectangle") }
                    NavigationStack { SettingsView() }
                        .tabItem { Label("设置", systemImage: "gearshape") }
                }
            } else if session.hasSession {
                VStack(spacing: 20) {
                    if let error = session.error {
                        ContentUnavailableView("暂时无法读取账本", systemImage: "wifi.exclamationmark", description: Text(error))
                        Button("重试") { Task { await session.restore() } }.buttonStyle(.borderedProminent)
                        Button("退出登录", role: .destructive) { Task { await session.signOut() } }
                    } else { ProgressView("正在读取账本…") }
                }.task { await session.restore() }
            } else { LoginView() }
        }
    }
}

extension Color {
    static let sumiGreen = Color(red: 0.16, green: 0.38, blue: 0.31)
}
