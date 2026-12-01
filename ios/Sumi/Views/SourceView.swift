import SwiftUI
import SumiCore

struct SourceView: View {
    @Environment(AppSession.self) private var session
    let reference: SourceReference
    @State private var document: SourceDocument?
    @State private var error: String?
    var body: some View {
        List {
            if let document {
                Section("来源信息") {
                    LabeledContent("提供方", value: document.source.provider)
                    LabeledContent("外部编号", value: document.source.externalId).textSelection(.enabled)
                    LabeledContent("保存版本", value: String(document.source.version))
                    LabeledContent("保存时间", value: document.source.recordedAt)
                    LabeledContent("保存方式", value: captureName(document.source.captureKind))
                    LabeledContent("关联位置", value: reference.recordLocator).textSelection(.enabled)
                    if !reference.active { Text("这份资料来自已关闭的历史证据关联。").font(.footnote).foregroundStyle(.secondary) }
                    else if reference.needsReview { Label("这份证据对应旧版本，需要复核。", systemImage: "exclamationmark.circle").foregroundStyle(.orange) }
                    Text("保存方式由提交方声明。内容哈希用于核对保存后的内容是否变化，不能证明外部材料真实。")
                        .font(.footnote).foregroundStyle(.secondary)
                }
                if let excerpt = document.excerpt, excerpt != .null {
                    Section("关联片段") { sourceText(excerpt.text) }
                }
                Section("已保存原文") { sourceText(document.source.body) }
                Section("保存校验") {
                    Text(document.source.contentHash).font(.caption.monospaced()).textSelection(.enabled)
                    if let uri = document.source.originUri, let url = try? URLs.validate(uri, allowQuery: true) {
                        Link("打开原始链接", destination: url)
                    }
                }
            } else if error == nil { ProgressView("正在读取来源…") }
            if let error { Text(error).foregroundStyle(.red); Button("重试") { Task { await load() } } }
        }.navigationTitle("来源资料").navigationBarTitleDisplayMode(.inline)
            .task(id: reference.sourceVersionId) { await load() }
    }
    private func sourceText(_ text: String) -> some View {
        Text(text).font(.system(.body, design: .monospaced)).textSelection(.enabled).frame(maxWidth: .infinity, alignment: .leading)
    }
    private func load() async {
        error = nil
        do {
            let response: Envelope<SourceDocument> = try await session.request("sources/\(reference.sourceVersionId.uuidString.lowercased())", query: [URLQueryItem(name: "record_locator", value: reference.recordLocator)])
            document = response.data
        } catch is CancellationError { }
        catch { if !Task.isCancelled { self.error = error.localizedDescription } }
    }
    private func captureName(_ kind: String) -> String {
        switch kind {
        case "original": return "原文"
        case "excerpt": return "摘录"
        case "ai_normalized": return "AI 整理内容"
        case "user_statement": return "用户陈述"
        default: return kind
        }
    }
}
