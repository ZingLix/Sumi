import SwiftUI
import SumiCore

struct TransactionDetailView: View {
    @Environment(AppSession.self) private var session
    let id: UUID
    @State private var detail: TransactionDetail?
    @State private var error: String?
    var body: some View {
        List {
            if let detail {
                TransactionInfoSections(transaction: detail.current.transaction, state: detail.current.state)
                if let claim = detail.reimbursementClaim {
                    Section("报销进度") {
                        LabeledContent("待报销余额", value: formatted(Money(currency: claim.original.currency, amountMinor: claim.remainingMinor)))
                        ForEach(claim.settlements, id: \.transactionId) { event in
                            NavigationLink { TransactionDetailView(id: event.transactionId) } label: {
                                VStack(alignment: .leading) {
                                    Text(event.postedOn + (event.receipt == nil ? " 转自付" : " 报销到账"))
                                    Text("核销 " + formatted(Money(currency: claim.original.currency, amountMinor: event.originalMinor)))
                                        .font(.caption).foregroundStyle(.secondary)
                                }
                            }
                        }
                    }
                }
                if !detail.qualityFlags.isEmpty {
                    Section("需要关注") {
                        ForEach(detail.qualityFlags, id: \.self) { Label(Quality.label($0), systemImage: "exclamationmark.circle").foregroundStyle(.orange) }
                        Text("已入账表示账务已提交，证据与对账状态需要分别查看。")
                            .font(.footnote).foregroundStyle(.secondary)
                    }
                }
                if let original = detail.current.transaction.movement.originalTransactionId {
                    Section("关联交易") { NavigationLink("查看原消费") { TransactionDetailView(id: original) } }
                }
                Section("来源依据") {
                    if detail.sources.isEmpty { Text("尚未关联来源资料").foregroundStyle(.secondary) }
                    ForEach(detail.sources) { source in
                        NavigationLink { SourceView(reference: source) } label: {
                            VStack(alignment: .leading, spacing: 5) {
                                Label(source.provider, systemImage: "doc.text")
                                Text(source.recordLocator).font(.caption).foregroundStyle(.secondary)
                                if !source.active { Text("历史关联").font(.caption).foregroundStyle(.secondary) }
                                else if source.needsReview { Text("来源已更新，关联证据待复核").font(.caption).foregroundStyle(.orange) }
                            }
                        }
                    }
                }
                Section("修改历史") {
                    ForEach(detail.history.reversed()) { history in
                        NavigationLink { HistoryView(history: history) } label: {
                            VStack(alignment: .leading, spacing: 5) {
                                Text("版本 \(history.version) · \(history.state == "voided" ? "已作废" : "已入账")")
                                Text(history.reason).font(.subheadline)
                                Text(history.recordedAt).font(.caption).foregroundStyle(.secondary)
                            }
                        }
                    }
                }
                Section("账务详情") {
                    DisclosureGroup("复式分录（\(detail.journal.count) 张凭证）") {
                        ForEach(Array(detail.journal.enumerated()), id: \.offset) { _, entry in
                            Text(entry.text).font(.caption.monospaced()).textSelection(.enabled)
                        }
                    }
                    DisclosureGroup("退款关系") { Text(detail.refundRelationships.text).font(.caption.monospaced()).textSelection(.enabled) }
                    DisclosureGroup("疑似重复交易") { Text(detail.duplicateCandidates.text).font(.caption.monospaced()).textSelection(.enabled) }
                    LabeledContent("交易 ID", value: id.uuidString.lowercased()).font(.caption).textSelection(.enabled)
                }
            } else if error == nil { ProgressView("正在读取交易…") }
            if let error {
                Text(error).foregroundStyle(.red)
                Button("重试") { Task { await load() } }
            }
        }.navigationTitle("交易详情").navigationBarTitleDisplayMode(.inline)
            .task(id: id) { await load() }.refreshable { await load() }
    }
    private func formatted(_ money: Money) -> String { money.formatted(precision: session.bootstrap?.precision(money.currency)) }
    private func load() async {
        error = nil
        do {
            let response: Envelope<TransactionDetail> = try await session.request("transactions/\(id.uuidString.lowercased())")
            detail = response.data
        } catch is CancellationError { }
        catch { if !Task.isCancelled { self.error = error.localizedDescription } }
    }
}

struct TransactionInfoSections: View {
    @Environment(AppSession.self) private var session
    let transaction: LedgerTransaction
    let state: String
    var body: some View {
        let movement = transaction.movement
        Section {
            VStack(alignment: .leading, spacing: 12) {
                Text(transaction.title).font(.title2.weight(.semibold))
                if let money = movement.principal {
                    Text(formatted(money)).font(.title.bold()).monospacedDigit().textSelection(.enabled)
                }
                Text("\(movement.kindName) · \(state == "voided" ? "已作废" : "已入账")").foregroundStyle(.secondary)
            }.padding(.vertical, 12)
        }
        Section("交易信息") {
            LabeledContent("发生日期", value: transaction.dateLabel)
            if let date = transaction.occurredAt { LabeledContent("发生时间", value: date) }
            if let amount = movement.reimbursableMinor, let money = movement.money {
                LabeledContent("垫付金额", value: formatted(Money(currency: money.currency, amountMinor: amount)))
            }
            if let date = movement.postedOn { LabeledContent("入账日期", value: date) }
            if let date = movement.asOf { LabeledContent("期初截止日", value: date) }
            if let id = movement.paymentAccountId { LabeledContent("付款账户", value: account(id)) }
            if let id = movement.receiptAccountId { LabeledContent("收款账户", value: account(id)) }
            if let id = movement.accountId { LabeledContent("账户", value: account(id)) }
            if let date = movement.paymentPostedOn { LabeledContent("转出入账日", value: date) }
            if let date = movement.receiptPostedOn { LabeledContent("到账日", value: date) }
            if let money = movement.toMoney { LabeledContent("到账金额", value: formatted(money)) }
            if let direction = movement.direction { LabeledContent("方向", value: direction == "in" ? "流入" : "流出") }
            if let money = movement.originalMoney ?? transaction.originalMoney { LabeledContent("原币金额", value: formatted(money)) }
            if let merchant = transaction.merchant { LabeledContent("原始商户", value: merchant) }
            if !transaction.description.isEmpty { LabeledContent("描述", value: transaction.description) }
            if let note = transaction.reviewNote { LabeledContent("处理备注", value: note) }
        }
        if let settlements = movement.settlements, let money = movement.money {
            Section("核销的垫付") {
                ForEach(settlements, id: \.expenseId) { part in
                    NavigationLink { TransactionDetailView(id: part.expenseId) } label: {
                        VStack(alignment: .leading) {
                            Text("原单核销 " + formatted(part.originalMoney))
                            Text("本次到账 " + formatted(Money(currency: money.currency, amountMinor: part.receiptMinor)))
                                .font(.caption).foregroundStyle(.secondary)
                        }
                    }
                }
            }
        }
        if let expense = movement.expenseId {
            Section("关联垫付") { NavigationLink("查看原垫付") { TransactionDetailView(id: expense) } }
        }
        if !transaction.allocations.isEmpty, let money = movement.principal {
            Section("分类拆分") {
                ForEach(Array(transaction.allocations.enumerated()), id: \.offset) { _, allocation in
                    LabeledContent {
                        Text(formatted(Money(currency: money.currency, amountMinor: allocation.amountMinor)))
                    } label: {
                        Text(session.bootstrap?.categoryName(allocation.categoryId) ?? "未分类")
                        if let period = allocation.coveredPeriod {
                            Text(period.label).font(.caption).foregroundStyle(.secondary)
                        }
                        if !allocation.tags.isEmpty {
                            Text(tagNames(allocation.tags)).font(.caption).foregroundStyle(.secondary)
                        }
                    }
                }
            }
        }
        if !transaction.fees.isEmpty {
            Section("手续费") {
                ForEach(Array(transaction.fees.enumerated()), id: \.offset) { _, fee in
                    LabeledContent(account(fee.paymentAccountId), value: formatted(fee.money))
                    Text("入账日期：\(fee.postedOn)").font(.caption).foregroundStyle(.secondary)
                    ForEach(Array(fee.allocations.enumerated()), id: \.offset) { _, allocation in
                        if let period = allocation.coveredPeriod {
                            LabeledContent(period.label, value: formatted(Money(currency: fee.money.currency, amountMinor: allocation.amountMinor)))
                                .font(.caption)
                        }
                    }
                }
            }
        }
        if !transaction.tags.isEmpty {
            Section("标签") {
                Text(tagNames(transaction.tags))
            }
        }
    }
    private func tagNames(_ tags: [UUID]) -> String {
        let preferences = session.bootstrap?.preferences
        return tags.map { id in
            if let project = preferences?.projects?.first(where: { $0.id == id }) {
                return "项目 · " + project.name
            }
            return preferences?.tags.first { $0.id == id }?.name ?? id.uuidString
        }.joined(separator: " · ")
    }
    private func account(_ id: UUID) -> String { session.bootstrap?.accountName(id) ?? id.uuidString }
    private func formatted(_ money: Money) -> String { money.formatted(precision: session.bootstrap?.precision(money.currency)) }
}

struct HistoryView: View {
    @Environment(AppSession.self) private var session
    let history: TransactionHistory
    @State private var operation: AuditOperation?
    @State private var error: String?
    var body: some View {
        List {
            Section("修改记录") {
                LabeledContent("记录时间", value: history.recordedAt)
                LabeledContent("修改理由", value: history.reason)
                if let operation {
                    LabeledContent("操作客户端", value: operation.clientId)
                    LabeledContent("操作接口", value: operation.tool)
                }
                LabeledContent("操作 ID", value: history.operationId.uuidString.lowercased()).font(.caption).textSelection(.enabled)
                if let error { Text(error).font(.footnote).foregroundStyle(.red) }
            }
            TransactionInfoSections(transaction: history.transaction, state: history.state)
        }.navigationTitle("版本 \(history.version)").navigationBarTitleDisplayMode(.inline)
            .task(id: history.operationId) {
                do {
                    let response: Envelope<AuditOperation> = try await session.request("operations/\(history.operationId.uuidString.lowercased())")
                    operation = response.data
                } catch is CancellationError { }
                catch { if !Task.isCancelled { self.error = error.localizedDescription } }
            }
    }
}
