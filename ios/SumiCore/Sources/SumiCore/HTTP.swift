import Foundation

public enum SumiError: LocalizedError {
    case invalid(String)
    case server(Int, String, String)
    case signedOut
    public var errorDescription: String? {
        switch self {
        case .invalid(let message): return message
        case .server(_, let code, let message):
            if code == "INVALID_CREDENTIALS" { return "用户名或密码不正确，或账户暂时不可用。" }
            if code == "RATE_LIMITED" { return "登录尝试过于频繁，请稍后重试。" }
            if code == "FORBIDDEN" { return "此客户端没有读取账本的权限，请检查授权或联系服务管理员。" }
            return message
        case .signedOut: return "登录已过期，请重新登录。"
        }
    }
    public var isStaleCursor: Bool {
        if case .server(_, "CURSOR_STALE", _) = self { return true }
        return false
    }
}

public enum URLs {
    public static func validate(_ text: String, allowQuery: Bool = false) throws -> URL {
        guard let url = URL(string: text), let c = URLComponents(url: url, resolvingAgainstBaseURL: false),
              let host = c.host, !host.isEmpty, c.user == nil, c.password == nil, c.fragment == nil,
              allowQuery || c.query == nil,
              c.scheme == "https" || (c.scheme == "http" && ["localhost", "127.0.0.1", "::1", "[::1]"].contains(host)) else {
            throw SumiError.invalid("请输入有效的 HTTPS 地址；本机开发可以使用 loopback HTTP。")
        }
        return url
    }
    public static func api(base: URL, path: String, query: [URLQueryItem] = []) -> URL {
        var c = URLComponents(url: base.appendingPathComponent("api/v1").appendingPathComponent(path), resolvingAgainstBaseURL: false)!
        c.queryItems = query.isEmpty ? nil : query
        return c.url!
    }
    public static func form(_ values: [String: String]) -> Data {
        let allowed = CharacterSet(charactersIn: "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789-._~")
        return Data(values.sorted { $0.key < $1.key }.map {
            "\($0.key.addingPercentEncoding(withAllowedCharacters: allowed)!)=\($0.value.addingPercentEncoding(withAllowedCharacters: allowed)!)"
        }.joined(separator: "&").utf8)
    }
}

/// Refuse redirects, so bearer tokens and token requests never follow an untrusted Location.
public final class HTTP: NSObject, URLSessionTaskDelegate, @unchecked Sendable {
    private lazy var session: URLSession = {
        let c = URLSessionConfiguration.ephemeral
        c.timeoutIntervalForRequest = 30
        c.urlCache = nil
        c.httpCookieStorage = nil
        c.requestCachePolicy = .reloadIgnoringLocalCacheData
        return URLSession(configuration: c, delegate: self, delegateQueue: nil)
    }()
    public override init() { super.init() }
    public func urlSession(_ session: URLSession, task: URLSessionTask, willPerformHTTPRedirection response: HTTPURLResponse, newRequest request: URLRequest, completionHandler: @escaping (URLRequest?) -> Void) {
        completionHandler(nil)
    }
    public func send(_ request: URLRequest) async throws -> (Data, Int) {
        let (data, response) = try await session.data(for: request)
        guard let response = response as? HTTPURLResponse else { throw SumiError.invalid("服务器没有返回有效响应。") }
        return (data, response.statusCode)
    }
    public static func decode<T: Decodable>(_ type: T.Type, data: Data) throws -> T {
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        return try decoder.decode(type, from: data)
    }
    public static func check(_ data: Data, status: Int) throws {
        guard (200..<300).contains(status) else {
            let object = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any]
            let error = object?["error"] as? [String: Any]
            // Do not surface untrusted token responses or HTML, which may contain credentials.
            throw SumiError.server(status, error?["code"] as? String ?? "HTTP_\(status)", error?["message"] as? String ?? "请求失败（HTTP \(status)）。")
        }
    }
}
