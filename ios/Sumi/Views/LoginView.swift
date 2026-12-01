import SwiftUI

struct LoginView: View {
    @Environment(AppSession.self) private var session
    @AppStorage("serverURL") private var serverURL = ""
    @AppStorage("username") private var username = ""
    @State private var password = ""
    var body: some View {
        NavigationStack {
            Form {
                Section {
                    VStack(alignment: .leading, spacing: 12) {
                        Image(systemName: "leaf.fill").font(.largeTitle).foregroundStyle(Color.sumiGreen)
                        Text("Sumi").font(.largeTitle.bold())
                        Text("每一笔，都有来处。").font(.title3)
                        Text("连接你的账本，查看交易、来源与修改记录。").foregroundStyle(.secondary)
                    }.padding(.vertical, 24).listRowBackground(Color.clear)
                }
                Section("连接账本") {
                    TextField("服务器地址（不含 /mcp）", text: $serverURL)
                        .textContentType(.URL).keyboardType(.URL).textInputAutocapitalization(.never).autocorrectionDisabled()
                        .accessibilityIdentifier("serverURL")
                    TextField("用户名", text: $username)
                        .textContentType(.username).textInputAutocapitalization(.never).autocorrectionDisabled().accessibilityIdentifier("username")
                    SecureField("密码", text: $password).textContentType(.password).accessibilityIdentifier("password")
                }
                Section {
                    Button {
                        Task { await session.login(server: serverURL, username: username, password: password); if session.hasSession { password = "" } }
                    } label: {
                        HStack {
                            Spacer()
                            if session.isConnecting { ProgressView() }
                            Text(session.isConnecting ? "正在连接…" : "登录账本")
                            Spacer()
                        }
                    }.disabled(session.isConnecting || serverURL.isEmpty || username.isEmpty || password.isEmpty)
                        .accessibilityIdentifier("login")
                } footer: {
                    Text("使用服务器管理员为你设置的账号。本版本仅可读取账本。")
                }
                if let error = session.error {
                    Section { Text(error).foregroundStyle(.red).accessibilityIdentifier("loginError") }
                }
            }.navigationTitle("欢迎使用").navigationBarTitleDisplayMode(.inline)
                .disabled(session.isConnecting)
        }
    }
}
