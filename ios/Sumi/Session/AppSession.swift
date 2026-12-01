import Foundation
import Observation
import SumiCore

private struct SavedSession: Codable {
    let baseURL: URL
    let username: String
    let accessToken: String
}

@MainActor @Observable
final class AppSession {
    var bootstrap: Bootstrap?
    var ledgerRevision: Int64?
    var isConnecting = false
    var error: String?
    var hasSession = false
    private(set) var serverName = ""
    private(set) var username = ""
    @ObservationIgnored private let http = HTTP()
    @ObservationIgnored private var saved: SavedSession?
    @ObservationIgnored private var generation = 0

    init() {
        do {
            if let data = try Keychain.read() {
                saved = try JSONDecoder().decode(SavedSession.self, from: data)
                hasSession = true
                serverName = saved?.baseURL.absoluteString ?? ""
                username = saved?.username ?? ""
            }
        } catch is DecodingError {
            try? Keychain.delete()
            self.error = "请重新登录以恢复会话。"
        } catch { self.error = error.localizedDescription }
    }

    func login(server: String, username: String, password: String) async {
        guard !isConnecting else { return }
        isConnecting = true
        error = nil
        defer { isConnecting = false }
        let epoch = generation
        do {
            let base = try URLs.validate(server.trimmingCharacters(in: .whitespacesAndNewlines).trimmingCharacters(in: CharacterSet(charactersIn: "/")))
            let (configData, configStatus) = try await http.send(URLRequest(url: URLs.api(base: base, path: "config")))
            try HTTP.check(configData, status: configStatus)
            let config = try HTTP.decode(ServerConfig.self, data: configData)
            guard config.apiVersion == "1", config.baseUrl == base.absoluteString else {
                throw SumiError.invalid("服务器返回的公开地址与填写地址不同，请使用 SUMI_BASE_URL 配置的地址。")
            }
            var request = URLRequest(url: URLs.api(base: base, path: "auth/login"))
            request.httpMethod = "POST"
            request.setValue("application/json", forHTTPHeaderField: "Content-Type")
            request.setValue("application/json", forHTTPHeaderField: "Accept")
            request.httpBody = try JSONSerialization.data(withJSONObject: ["username":username, "password":password])
            let (data, status) = try await http.send(request)
            try HTTP.check(data, status: status)
            let tokens = try HTTP.decode(LoginResponse.self, data: data)
            guard tokens.tokenType.lowercased() == "bearer", !tokens.accessToken.isEmpty else { throw SumiError.invalid("服务器返回的登录会话无效。") }
            try Task.checkCancellation()
            guard generation == epoch else { throw CancellationError() }
            let credentials = SavedSession(baseURL: base, username: username.trimmingCharacters(in: .whitespacesAndNewlines), accessToken: tokens.accessToken)
            try Keychain.write(JSONEncoder().encode(credentials))
            saved = credentials
            hasSession = true
            serverName = base.absoluteString
            self.username = credentials.username
        } catch is CancellationError { }
        catch { self.error = error.localizedDescription }
    }

    func restore() async {
        guard saved != nil else { return }
        error = nil
        do {
            let response: Envelope<Bootstrap> = try await request("bootstrap", method: "POST")
            bootstrap = response.data
            ledgerRevision = response.ledgerRevision
        } catch is CancellationError { }
        catch { self.error = error.localizedDescription }
    }

    func signOut() async {
        guard !isConnecting else { return }
        isConnecting = true
        defer { isConnecting = false }
        var revokeError: String?
        if let credentials = saved {
            var request = URLRequest(url: URLs.api(base: credentials.baseURL, path: "auth/logout"))
            request.httpMethod = "POST"
            request.setValue("Bearer \(credentials.accessToken)", forHTTPHeaderField: "Authorization")
            do {
                let (data, status) = try await http.send(request)
                if status != 401 { try HTTP.check(data, status: status) }
            } catch { revokeError = "已退出本机；服务器会话未能撤销，可重设密码使旧会话失效。" }
        }
        clearSession()
        if error == nil { error = revokeError }
    }

    func request<T: Decodable>(_ path: String, method: String = "GET", query: [URLQueryItem] = []) async throws -> T {
        let epoch = generation
        guard let credentials = saved else { throw SumiError.signedOut }
        var request = URLRequest(url: URLs.api(base: credentials.baseURL, path: path, query: query))
        request.httpMethod = method
        request.setValue("Bearer \(credentials.accessToken)", forHTTPHeaderField: "Authorization")
        request.setValue("application/json", forHTTPHeaderField: "Accept")
        let (data, status) = try await http.send(request)
        try Task.checkCancellation()
        guard generation == epoch else { throw CancellationError() }
        if status == 401 {
            clearSession()
            throw SumiError.signedOut
        }
        try HTTP.check(data, status: status)
        return try HTTP.decode(T.self, data: data)
    }

    private func clearSession() {
        generation += 1
        saved = nil
        hasSession = false
        bootstrap = nil
        ledgerRevision = nil
        error = nil
        do { try Keychain.delete() }
        catch { self.error = error.localizedDescription }
    }
}
