import Foundation
import XCTest
@testable import SumiCore

final class CoreTests: XCTestCase {
    func testPasswordLoginResponse() throws {
        let response = try HTTP.decode(LoginResponse.self, data: Data(#"{"access_token":"synthetic-session","token_type":"Bearer","expires_at":"2026-11-15T00:00:00Z","read_only":true}"#.utf8))
        XCTAssertEqual(response.accessToken, "synthetic-session")
        XCTAssertEqual(response.tokenType, "Bearer")
        XCTAssertEqual(response.expiresAt, "2026-11-15T00:00:00Z")
        XCTAssertEqual(SumiError.server(401,"INVALID_CREDENTIALS","").errorDescription, "用户名或密码不正确，或账户暂时不可用。")
    }
    func testMoneyKeepsFullServerPrecision() {
        XCTAssertEqual(Money(currency: "CNY", amountMinor: "99999999999999999999999999999999999999").formatted(precision: 2), "CNY 999,999,999,999,999,999,999,999,999,999,999,999.99")
        XCTAssertEqual(Money(currency: "JPY", amountMinor: "-1234").formatted(precision: 0), "JPY −1,234")
        XCTAssertEqual(Money(currency: "KWD", amountMinor: "1").formatted(precision: 3), "KWD 0.001")
        XCTAssertEqual(Money(currency: "CNY", amountMinor: "0").formatted(precision: 2), "CNY 0.00")
        XCTAssertEqual(Money(currency: "USD", amountMinor: "10000").formatted(precision: 2), "USD 100.00")
    }

    func testDiscoveryAndAPIKeepSubpathAndRejectUnsafeURLs() throws {
        let base = try URLs.validate("https://example.com:8443/apps/sumi")
        let api = URLs.api(base: base, path: "transactions", query: [URLQueryItem(name: "q", value: "咖啡 & tea")])
        XCTAssertEqual(api.path, "/apps/sumi/api/v1/transactions")
        XCTAssertEqual(URLComponents(url: api, resolvingAgainstBaseURL: false)?.queryItems?.first?.value, "咖啡 & tea")
        for unsafe in ["http://evil.example", "https://user:pass@example.com", "https://example.com/#fragment", "https://example.com/?token=private", "file:///tmp/ledger"] {
            XCTAssertThrowsError(try URLs.validate(unsafe))
        }
        XCTAssertNoThrow(try URLs.validate("http://127.0.0.1:8080"))
    }

    func testTransactionDecodingPreservesUnknownDateAndAmountStrings() throws {
        let json = #"{"data":{"items":[{"id":"00000000-0000-0000-0000-000000000001","version":1,"state":"posted","quality_flags":["occurrence_date_unknown"],"transaction":{"occurred_on":null,"occurred_period":"2026-09","description":"咖啡","movement":{"kind":"expense","money":{"currency":"CNY","amount_minor":"12345678901234567890123456789012345678"},"posted_on":"2026-10-01"},"allocations":[],"fees":[],"tags":[]}}],"next_cursor":"opaque"},"ledger_revision":12}"#
        let page = try HTTP.decode(Envelope<TransactionPage>.self, data: Data(json.utf8))
        XCTAssertNil(page.data.items[0].transaction.occurredOn)
        XCTAssertEqual(page.data.items[0].transaction.movement.principal?.amountMinor, "12345678901234567890123456789012345678")
        XCTAssertEqual(page.data.items[0].transaction.title, "咖啡")
        XCTAssertEqual(page.data.nextCursor, "opaque")
        XCTAssertEqual(page.ledgerRevision, 12)
    }

    func testHTTPErrorDoesNotEchoCredentials() {
        XCTAssertThrowsError(try HTTP.check(Data(#"{"error":"invalid_grant","error_description":"secret-token"}"#.utf8), status: 400)) { error in
            XCTAssertFalse(error.localizedDescription.contains("secret-token"))
        }
    }
}
