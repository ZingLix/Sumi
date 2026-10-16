import SwiftUI

struct SettingsView: View {
    @Environment(AppSession.self) private var session
    var body: some View {
        Form {
            Section("当前账本") {
                LabeledContent("服务器", value: session.serverName)
                LabeledContent("用户名", value: session.username)
                if let bootstrap = session.bootstrap {
                    LabeledContent("展示币种", value: bootstrap.ledger.reportingCurrency)
                    LabeledContent("账本时区", value: bootstrap.ledger.timezone)
                }
                LabeledContent("访问权限", value: "只读")
            }
            Section {
                Button("刷新账户与分类") { Task { await session.restore() } }
                if let error = session.error { Text(error).foregroundStyle(.red) }
                Button("退出登录", role: .destructive) { Task { await session.signOut() } }
            }
        }.navigationTitle("设置")
    }
}
