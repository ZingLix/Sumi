import Foundation

public struct Envelope<T: Decodable>: Decodable {
    public let data: T
    public let ledgerRevision: Int64
}

public struct ServerConfig: Codable {
    public let apiVersion: String
    public let baseUrl: String
    public let resource: String
    public let issuer: String
    public let scopes: [String]
    public let readOnly: Bool
}
public struct LoginResponse: Decodable {
    public let accessToken: String
    public let tokenType: String
    public let expiresAt: String
}

public struct Bootstrap: Decodable {
    public let ledger: Ledger
    public let accounts: [Account]
    public let preferences: Preferences
    public let currencies: [Currency]

    public func accountName(_ id: UUID?) -> String {
        guard let id else { return "未知账户" }
        return accounts.first { $0.id == id }?.name ?? "未知账户"
    }
    public func categoryName(_ id: UUID?) -> String {
        guard let id else { return "未分类" }
        return preferences.categories.first { $0.id == id }?.name ?? "未分类"
    }
    public func precision(_ currency: String) -> Int? {
        currencies.first { $0.code == currency }?.precision
    }
}
public struct Ledger: Decodable {
    public let id: UUID
    public let reportingCurrency: String
    public let timezone: String
}
public struct Account: Decodable, Identifiable {
    public let id: UUID
    public let name: String
    public let kind: String
    public let currency: String
    public let role: String?
    public let active: Bool
}
public struct Preferences: Decodable {
    public let projects: [NamedEntity]?
    public let categories: [NamedEntity]
    public let tags: [NamedEntity]
}
public struct NamedEntity: Decodable, Identifiable {
    public let id: UUID
    public let name: String
}
public struct Currency: Decodable {
    public let code: String
    public let precision: Int
}

public struct TransactionPage: Decodable {
    public let items: [TransactionRecord]
    public let nextCursor: String?
}
public struct TransactionRecord: Decodable, Identifiable {
    public let id: UUID
    public let version: Int64
    public let state: String
    public let transaction: LedgerTransaction
    public let qualityFlags: [String]?
}
public struct LedgerTransaction: Decodable {
    public let occurredOn: String?
    public let occurredAt: String?
    public let occurredPeriod: String?
    public let description: String
    public let merchant: String?
    public let normalizedMerchant: String?
    public let reviewNote: String?
    public let originalMoney: Money?
    public let movement: Movement
    public let allocations: [Allocation]
    public let fees: [Fee]
    public let tags: [UUID]
    public let inferredPostingAccounts: [UUID]?

    public var title: String {
        [normalizedMerchant, merchant, description.isEmpty ? nil : description]
            .compactMap { $0 }.first(where: { !$0.isEmpty }) ?? movement.kindName
    }
    public var dateLabel: String { occurredOn ?? occurredPeriod.map { "\($0)（日期不完整）" } ?? "发生日期未知" }
}
public struct Movement: Decodable {
    public let kind: String
    public let money: Money?
    public let fromMoney: Money?
    public let toMoney: Money?
    public let originalMoney: Money?
    public let paymentAccountId: UUID?
    public let receiptAccountId: UUID?
    public let accountId: UUID?
    public let originalTransactionId: UUID?
    public let postedOn: String?
    public let paymentPostedOn: String?
    public let receiptPostedOn: String?
    public let asOf: String?
    public let direction: String?
    public let transferInTransit: Bool?
    public let reimbursableMinor: String?
    public let settlements: [ClaimSettlement]?
    public let expenseId: UUID?
    public var principal: Money? { money ?? fromMoney }
    public var kindName: String {
        switch kind {
        case "expense": return reimbursableMinor == nil ? "支出" : "含报销垫付"
        case "reimbursement": return "报销到账"
        case "reimbursement_writeoff": return "垫付转自付"
        case "income": return "收入"
        case "transfer": return "转账"
        case "refund": return "退款"
        case "opening": return "期初余额"
        default: return transferInTransit == true ? "在途转账" : "待查资金"
        }
    }
    public var symbol: String {
        switch kind {
        case "expense": return "arrow.up.right"
        case "reimbursement": return "arrow.down.left"
        case "reimbursement_writeoff": return "doc.text"
        case "income": return "arrow.down.left"
        case "transfer": return "arrow.left.arrow.right"
        case "refund": return "arrow.uturn.backward"
        case "opening": return "building.columns"
        default: return "questionmark"
        }
    }
}
public struct Money: Codable, Equatable {
    public let currency: String
    public let amountMinor: String

    public init(currency: String, amountMinor: String) {
        self.currency = currency
        self.amountMinor = amountMinor
    }
    /// String-only formatting preserves the server's entire 38-digit range.
    public func formatted(precision: Int?) -> String {
        guard let precision, (0...8).contains(precision) else { return "\(currency) \(amountMinor) 最小单位" }
        let negative = amountMinor.hasPrefix("-")
        let digits = negative ? String(amountMinor.dropFirst()) : amountMinor
        guard !digits.isEmpty, digits.utf8.allSatisfy({ (48...57).contains($0) }) else { return "\(currency) —" }
        let padded = String(repeating: "0", count: max(0, precision + 1 - digits.count)) + digits
        let split = padded.index(padded.endIndex, offsetBy: -precision)
        let integer = String(padded[..<split])
        let grouped = integer.reversed().enumerated().map { index, char in
            (index > 0 && index % 3 == 0 ? "," : "") + String(char)
        }.joined().reversed()
        let fraction = precision == 0 ? "" : "." + padded[split...]
        return "\(currency) \(negative ? "−" : "")\(String(grouped))\(fraction)"
    }
}
public struct CoveredPeriod: Decodable {
    public let startOn: String
    public let endOn: String
    public let basis: String

    public var label: String {
        let dates = startOn == endOn ? startOn : "\(startOn) 至 \(endOn)"
        let source = ["documented": "来源记载", "user_confirmed": "本人确认", "inferred": "推定"][basis] ?? basis
        return "所属期间 " + dates + "（" + source + "）"
    }
}
public struct Allocation: Decodable {
    public let coveredPeriod: CoveredPeriod?
    public let allocationId: UUID?
    public let categoryId: UUID?
    public let amountMinor: String
    public let tags: [UUID]
}
public struct Fee: Decodable {
    public let paymentAccountId: UUID
    public let money: Money
    public let postedOn: String
    public let allocations: [Allocation]
}
public struct ClaimSettlement: Decodable {
    public let expenseId: UUID
    public let originalMoney: Money
    public let receiptMinor: String
}
public struct ReimbursementClaim: Decodable {
    public let original: Money
    public let remainingMinor: String
    public let settlements: [ClaimEvent]
}
public struct ClaimEvent: Decodable {
    public let transactionId: UUID
    public let postedOn: String
    public let originalMinor: String
    public let receipt: Money?
}
public struct TransactionDetail: Decodable {
    public let reimbursementClaim: ReimbursementClaim?
    public let current: TransactionRecord
    public let history: [TransactionHistory]
    public let qualityFlags: [String]
    public let sources: [SourceReference]
    public let journal: [JSONValue]
    public let refundRelationships: JSONValue
    public let duplicateCandidates: JSONValue
}
public struct TransactionHistory: Decodable, Identifiable {
    public var id: Int64 { version }
    public let version: Int64
    public let transaction: LedgerTransaction
    public let state: String
    public let reason: String
    public let operationId: UUID
    public let recordedAt: String
}
public struct AuditOperation: Decodable {
    public let operationId: UUID
    public let clientId: String
    public let tool: String
    public let recordedAt: String
}
public struct SourceReference: Decodable, Identifiable {
    public let id: UUID
    public let sourceVersionId: UUID
    public let sourceId: UUID
    public let provider: String
    public let externalId: String
    public let recordLocator: String
    public let captureKind: String
    public let active: Bool
    public let needsReview: Bool
}
public struct SourceDocument: Decodable {
    public let source: ArchivedSource
    public let excerpt: JSONValue?
}
public struct ArchivedSource: Decodable {
    public let id: UUID
    public let body: String
    public let provider: String
    public let externalId: String
    public let captureKind: String
    public let contentHash: String
    public let version: Int64
    public let originUri: String?
    public let recordedAt: String
}

public enum JSONValue: Codable, Equatable {
    case object([String: JSONValue]), array([JSONValue]), string(String), number(Decimal), bool(Bool), null
    public init(from decoder: Decoder) throws {
        let c = try decoder.singleValueContainer()
        if c.decodeNil() { self = .null }
        else if let v = try? c.decode(Bool.self) { self = .bool(v) }
        else if let v = try? c.decode(String.self) { self = .string(v) }
        else if let v = try? c.decode(Decimal.self) { self = .number(v) }
        else if let v = try? c.decode([JSONValue].self) { self = .array(v) }
        else { self = .object(try c.decode([String: JSONValue].self)) }
    }
    public func encode(to encoder: Encoder) throws {
        var c = encoder.singleValueContainer()
        switch self {
        case .null: try c.encodeNil()
        case .bool(let v): try c.encode(v)
        case .string(let v): try c.encode(v)
        case .number(let v): try c.encode(v)
        case .array(let v): try c.encode(v)
        case .object(let v): try c.encode(v)
        }
    }
    public var text: String {
        if case .string(let value) = self { return value }
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.prettyPrinted, .sortedKeys, .withoutEscapingSlashes]
        return (try? String(decoding: encoder.encode(self), as: UTF8.self)) ?? ""
    }
}

public enum Quality {
    public static func label(_ flag: String) -> String {
        switch flag {
        case "evidence_missing": return "证据不完整"
        case "evidence_needs_review": return "证据待复核"
        case "uncategorized": return "未分类"
        case "uncategorized_fee": return "手续费未分类"
        case "unknown_payment_account": return "付款账户未知"
        case "posting_date_inferred": return "入账日期为推断值"
        case "occurrence_date_unknown": return "发生日期未知"
        case "transfer_in_transit": return "转账尚未到账"
        case "unresolved_movement": return "资金用途待查"
        default: return flag
        }
    }
}
