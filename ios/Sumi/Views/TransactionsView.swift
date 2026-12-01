import SwiftUI
import SumiCore

private struct TransactionFilter: Hashable {
    var search = ""
    var account = ""
    var kind = ""
    var currency = ""
    var includeVoided = false
    var monthOnly = false
    func query(timezone: String) -> [URLQueryItem] {
        var values = [URLQueryItem(name: "limit", value: "50")]
        for (name, value) in [("q", search.trimmingCharacters(in: .whitespacesAndNewlines)), ("account_id", account), ("kind", kind), ("currency", currency)] where !value.isEmpty {
            values.append(URLQueryItem(name: name, value: value))
        }
        if includeVoided { values.append(URLQueryItem(name: "include_voided", value: "true")) }
        if monthOnly {
            var calendar = Calendar(identifier: .gregorian)
            calendar.timeZone = TimeZone(identifier: timezone) ?? .gmt
            if let interval = calendar.dateInterval(of: .month, for: Date()) {
                let formatter = DateFormatter()
                formatter.locale = Locale(identifier: "en_US_POSIX")
                formatter.calendar = calendar
                formatter.timeZone = calendar.timeZone
                formatter.dateFormat = "yyyy-MM-dd"
                values.append(URLQueryItem(name: "from", value: formatter.string(from: interval.start)))
                values.append(URLQueryItem(name: "before", value: formatter.string(from: interval.end)))
            }
        }
        return values
    }
}

struct TransactionsView: View {
    @Environment(AppSession.self) private var session
    @State private var filter = TransactionFilter()
    @State private var showFilters = false
    @State private var items: [TransactionRecord] = []
    @State private var nextCursor: String?
    @State private var loading = true
    @State private var loadingMore = false
    @State private var error: String?
    @State private var notice: String?
    @State private var loadID = UUID()
    @State private var updatedAt: Date?

    private var groups: [(date: String, items: [TransactionRecord])] {
        var result: [(String, [TransactionRecord])] = []
        for item in items {
            let date = item.transaction.occurredOn ?? "日期未确定"
            if result.last?.0 == date { result[result.count - 1].1.append(item) }
            else { result.append((date, [item])) }
        }
        return result
    }
    var body: some View {
        List {
            if let notice { Section { Label(notice, systemImage: "arrow.clockwise").font(.footnote).foregroundStyle(.secondary) } }
            if let error {
                Section {
                    Text(error).foregroundStyle(.red)
                    Button("重试") { Task { await load(reset: items.isEmpty) } }
                }
            }
            if loading { HStack { Spacer(); ProgressView("正在读取交易…"); Spacer() }.listRowBackground(Color.clear) }
            if !loading && items.isEmpty && error == nil {
                ContentUnavailableView("暂无交易", systemImage: "tray", description: Text("调整筛选条件，或在导入账单后下拉刷新。"))
                    .listRowBackground(Color.clear)
            }
            ForEach(groups, id: \.date) { group in
                Section(group.date) {
                    ForEach(group.items) { item in
                        NavigationLink { TransactionDetailView(id: item.id) } label: {
                            TransactionRow(item: item)
                        }
                    }
                }
            }
            if nextCursor != nil {
                HStack {
                    Spacer()
                    Button { Task { await load(reset: false) } } label: {
                        if loadingMore { ProgressView() } else { Text("加载更多交易") }
                    }.disabled(loadingMore || loading)
                    Spacer()
                }.listRowBackground(Color.clear)
            }
            if let updatedAt {
                HStack { Spacer(); Text("更新于 \(updatedAt.formatted(date: .omitted, time: .shortened))").font(.caption).foregroundStyle(.secondary); Spacer() }
                    .listRowBackground(Color.clear)
            }
        }
        .navigationTitle("交易")
        .searchable(text: $filter.search, prompt: "搜索商户、描述或备注")
        .toolbar { Button { showFilters = true } label: { Label("筛选", systemImage: "line.3.horizontal.decrease") } }
        .sheet(isPresented: $showFilters) { filterSheet }
        .refreshable { await load(reset: true) }
        .task(id: filter) {
            do { try await Task.sleep(for: .milliseconds(300)); try Task.checkCancellation(); await load(reset: true) }
            catch { }
        }
    }

    private var filterSheet: some View {
        NavigationStack {
            Form {
                Toggle("只看本月", isOn: $filter.monthOnly)
                Picker("账户", selection: $filter.account) {
                    Text("全部账户").tag("")
                    ForEach(session.bootstrap?.accounts.filter { $0.role == nil } ?? []) { account in Text(account.name).tag(account.id.uuidString.lowercased()) }
                }
                Picker("类型", selection: $filter.kind) {
                    Text("全部类型").tag("")
                    Text("支出").tag("expense"); Text("收入").tag("income")
                    Text("转账").tag("transfer"); Text("退款").tag("refund")
                    Text("报销到账").tag("reimbursement"); Text("垫付转自付").tag("reimbursement_writeoff")
                    Text("待查资金").tag("unresolved_movement"); Text("期初余额").tag("opening")
                }
                Picker("币种", selection: $filter.currency) {
                    Text("全部币种").tag("")
                    ForEach(session.bootstrap?.currencies ?? [], id: \.code) { Text($0.code).tag($0.code) }
                }
                Toggle("包含已作废交易", isOn: $filter.includeVoided)
                Button("重置筛选") { filter = TransactionFilter() }
            }.navigationTitle("筛选交易").navigationBarTitleDisplayMode(.inline)
                .toolbar { ToolbarItem(placement: .confirmationAction) { Button("完成") { showFilters = false } } }
        }
    }

    private func load(reset: Bool) async {
        if !reset && (loading || loadingMore || nextCursor == nil) { return }
        if reset { loadID = UUID(); loading = true; loadingMore = false; nextCursor = nil; items = []; notice = nil }
        else { loadingMore = true }
        let token = loadID
        let requestedFilter = filter
        error = nil
        var query = filter.query(timezone: session.bootstrap?.ledger.timezone ?? "UTC")
        if !reset, let nextCursor { query.append(URLQueryItem(name: "cursor", value: nextCursor)) }
        defer { if token == loadID { loading = false; loadingMore = false } }
        do {
            let response: Envelope<TransactionPage> = try await session.request("transactions", query: query)
            guard token == loadID, requestedFilter == filter, !Task.isCancelled else { return }
            let existing = Set(items.map(\.id))
            items += response.data.items.filter { !existing.contains($0.id) }
            nextCursor = response.data.nextCursor
            updatedAt = Date()
        } catch is CancellationError { }
        catch let failure as SumiError where failure.isStaleCursor {
            guard token == loadID else { return }
            await load(reset: true)
            notice = "账本已有更新，已重新读取最新交易。"
        } catch {
            guard token == loadID, !Task.isCancelled else { return }
            self.error = error.localizedDescription
        }
    }
}

struct TransactionRow: View {
    @Environment(AppSession.self) private var session
    let item: TransactionRecord
    var body: some View {
        let transaction = item.transaction
        let movement = transaction.movement
        HStack(alignment: .top, spacing: 12) {
            Image(systemName: movement.symbol).font(.headline).foregroundStyle(Color.sumiGreen)
                .frame(width: 36, height: 36).background(Color.sumiGreen.opacity(0.08), in: RoundedRectangle(cornerRadius: 12))
            VStack(alignment: .leading, spacing: 5) {
                Text(transaction.title).font(.body.weight(.medium)).lineLimit(2)
                Text(movement.kind == "reimbursement_writeoff" ? movement.kindName :
                    movement.kindName + " · " + (session.bootstrap?.accountName(movement.paymentAccountId ?? movement.receiptAccountId ?? movement.accountId) ?? ""))
                    .font(.caption).foregroundStyle(.secondary)
                if item.state == "voided" { Text("已作废").font(.caption).foregroundStyle(.secondary) }
                else if let flags = item.qualityFlags, !flags.isEmpty {
                    Label(Quality.label(flags[0]) + (flags.count > 1 ? "等 \(flags.count) 项" : ""), systemImage: "exclamationmark.circle")
                        .font(.caption).foregroundStyle(.orange)
                }
            }
            Spacer(minLength: 4)
            if let money = movement.principal {
                Text(money.formatted(precision: session.bootstrap?.precision(money.currency)))
                    .font(.subheadline.weight(.semibold)).monospacedDigit().multilineTextAlignment(.trailing)
                    .foregroundStyle(["income", "refund", "reimbursement"].contains(movement.kind) ? Color.sumiGreen : Color.primary)
                    .strikethrough(item.state == "voided")
            }
        }.padding(.vertical, 6)
    }
}
