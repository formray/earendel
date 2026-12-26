import SwiftUI
import AppKit

struct LibraryModel: Identifiable, Equatable {
    let choice: ModelChoice?
    let offer: ModelOffer?
    let note: String?
    var id: String { offer?.file ?? choice?.file ?? name }
    var name: String { offer?.name ?? choice?.title ?? "" }
    var role: String { levelName(choice?.role ?? offer?.tier ?? "") }
    var fits: Bool? { choice?.fits ?? offer?.fits }
    var compatible: Bool { fits != false }
    var quant: String { (choice?.quant ?? offer?.quant).flatMap { $0.isEmpty ? nil : $0 } ?? "—" }
    var ram: String { choice.map { MachineInfo.gb($0.gb) } ?? offer?.estimatedGB.map { "≈" + MachineInfo.gb($0) } ?? "—" }
    var disk: String { (choice?.diskBytes ?? offer?.size).map(L10n.size) ?? "—" }
    var context: String { (choice?.window ?? offer?.referenceWindow).map { "\($0 / 1024)K" } ?? "—" }
    var isDefault: Bool { choice?.isDefault == true }
    var reason: String { L("Serve un Mac più grande") + " · " + ram }
}

final class ModelLibraryStore: ObservableObject {
    @Published var models: [LibraryModel] = []
    @Published var levels: [LocalModelRow] = []
    @Published var info: MachineInfo?
    var machine: String { info?.facts.map { $0.1 }.joined(separator: " · ") ?? L("Questo Mac") }
    var engine: String { info?.runtime ?? L("Motore locale") }
    var warning: String? { info?.warning }
    var installed: Set<String> { Set(models.compactMap { model in
        guard let offer = model.offer, offer.installed || offer.arcLevel != nil else { return nil }
        return model.id
    }) }
    var loaded: Set<String> { Set(models.compactMap { model in
        guard levels.contains(where: { $0.state == "loaded" && ($0.path?.hasSuffix("/" + model.id) == true || $0.model == model.name) }) else { return nil }
        return model.id
    }) }
    var selected: [String:String] {
        var result: [String:String] = [:]
        for model in models {
            if let role = model.offer?.usedBy { result[levelName(role)] = model.id }
        }
        for level in levels {
            if let model = models.first(where: { level.path?.hasSuffix("/" + $0.id) == true || level.model == $0.name }) {
                result[levelName(level.role)] = model.id
            }
        }
        return result
    }
    func pairingSummary(for model: LibraryModel) -> String {
        guard let choice = model.choice, choice.fits, choice.role != "light" else { return model.offer.map { catalogText($0.about) } ?? "" }
        return choice.lightBeside ? L("Arc Light accanto") : L("da solo, senza Arc Light")
    }
    var select: (LibraryModel) -> Void = { _ in }
    var download: (LibraryModel) -> Void = { _ in }
    var cancel: (LibraryModel) -> Void = { _ in }
    var remove: (LibraryModel) -> Void = { _ in }
    var assign: (LibraryModel, String) -> Void = { _, _ in }
    var reset: (String) -> Void = { _ in }
    var configure: (String) -> Void = { _ in }
    @Published var activeRole: String?

    var transfers: [LibraryModel] { models.filter { $0.offer?.downloading == true } }
}

private struct LibraryAction: View {
    let model: LibraryModel
    @ObservedObject var store: ModelLibraryStore

    @State private var choosingRole = false

    private func icon(_ symbol: String) -> some View {
        Image(systemName: symbol).resizable().scaledToFit().frame(width: 15, height: 15)
            .frame(width: 28, height: 28).contentShape(Rectangle())
    }

    var body: some View {
        if let offer = model.offer {
            if let transfer = offer.download, offer.downloading {
                VStack(alignment: .leading, spacing: 3) {
                    HStack {
                        if transfer.total > 0 {
                            ProgressView(value: Double(transfer.done), total: Double(max(transfer.done, transfer.total)))
                        } else { ProgressView().controlSize(.small) }
                        Button { store.cancel(model) } label: { icon("xmark.circle") }
                            .buttonStyle(.plain).accessibilityLabel(L("Annulla download")).accessibilityIdentifier("library-cancel-" + model.id)
                    }
                    Text(transfer.state == "verifying" ? offer.stateText :
                         L10n.size(transfer.done) + " / " + L10n.size(transfer.total)).font(.caption.monospacedDigit())
                }
            } else if store.installed.contains(model.id) {
                if offer.arcLevel == nil && offer.path != nil {
                    Button { store.remove(model) } label: { icon("trash") }
                        .buttonStyle(.plain).accessibilityLabel(L("Rimuovi dal Mac")).help(L("Rimuovi dal Mac")).accessibilityIdentifier("library-remove-" + model.id)
                }
                if offer.installed && offer.path != nil {
                    Button { choosingRole.toggle() } label: { icon("ellipsis.circle") }
                        .buttonStyle(.plain)
                        .accessibilityLabel(L("Usa per un altro livello…"))
                        .help(L("Usa per un altro livello…"))
                        .accessibilityIdentifier("library-assign-" + model.id)
                        .popover(isPresented: $choosingRole) {
                            VStack(alignment: .leading, spacing: 3) {
                                ForEach(LibraryRoles.roles, id: \.self) { role in
                                    Button {
                                        choosingRole = false
                                        store.assign(model, role.lowercased())
                                    } label: {
                                        Text(L("Usa come") + " Arc " + role)
                                            .frame(maxWidth: .infinity, alignment: .leading)
                                            .padding(.horizontal, 8).frame(height: 28)
                                            .contentShape(Rectangle())
                                    }
                                    .buttonStyle(.plain)
                                    .disabled(store.selected[role] == model.id)
                                }
                            }.padding(6).fixedSize()
                                .onExitCommand { choosingRole = false }
                        }
                }
            } else if model.compatible {
                Button { store.download(model) } label: { icon("arrow.down.circle") }
                    .buttonStyle(.plain).accessibilityLabel(L("Scarica")).help(L("Scarica")).accessibilityIdentifier("library-download-" + model.id)
            }
        }
    }
}

extension Color {
    static let modelSelection = Color(nsColor: EarendelPalette.dynamic(light: 0x116A73, dark: 0x78BBC0))
    static let modelWarning = Color(nsColor: EarendelPalette.dynamic(light: 0x855100, dark: 0xF5AD51))
}

struct SettingsPillStyle: ButtonStyle {
    var primary = false
    @Environment(\.isEnabled) private var enabled
    func makeBody(configuration: Configuration) -> some View {
        configuration.label.font(.system(size: 12, weight: .semibold))
            .foregroundStyle(primary ? Color.white : Color.primary)
            .padding(.horizontal, 13).frame(height: 32)
            .background(primary ? Color(red: 0.055, green: 0.38, blue: 0.41) : Color.primary.opacity(configuration.isPressed ? 0.11 : 0.045), in: Capsule())
            .overlay(Capsule().strokeBorder(Color.primary.opacity(0.14)))
            .contentShape(Rectangle())
            .opacity(enabled ? (configuration.isPressed ? 0.82 : 1) : 0.48)
    }
}

struct SettingsDisclosureMark: View {
    let expanded: Bool
    var body: some View {
        Image(systemName: expanded ? "chevron.down" : "chevron.right")
            .font(.system(size: 10, weight: .semibold)).foregroundStyle(.secondary)
            .frame(width: 12).accessibilityHidden(true)
    }
}


struct LibraryRoles: View {
    @ObservedObject var store: ModelLibraryStore
    static let roles = ["Light", "Medium", "Heavy"]

    private func symbol(_ role: String) -> String {
        switch role {
        case "Light": return "bolt.fill"
        case "Medium": return "square.stack.3d.up.fill"
        default: return "cpu.fill"
        }
    }

    private func purpose(_ role: String) -> String {
        switch role {
        case "Light": return L("Attività quotidiane")
        case "Medium": return L("Lavori e chat lunghe")
        default: return L("Lavori impegnativi")
        }
    }

    private func assigned(_ role: String) -> LibraryModel? {
        store.models.first { $0.id == store.selected[role] }
    }

    var body: some View {
        HStack(alignment: .top, spacing: 10) {
            ForEach(Self.roles, id: \.self) { role in roleCard(role) }
        }
        .fixedSize(horizontal: false, vertical: true)
    }

    private func roleCard(_ role: String) -> some View {
        let level = store.levels.first { levelName($0.role) == role }
        let modelName = level.flatMap { $0.model.isEmpty ? nil : $0.model } ?? assigned(role)?.name ?? L("Non assegnato")
        let selected = store.activeRole == role
        let roleID = role.lowercased()
        let accessibilityName: String = ["Arc " + role, modelName, purpose(role)].joined(separator: ", ")
        let roleHelp: String = [level?.facts ?? "", level?.path ?? ""].filter { !$0.isEmpty }.joined(separator: "\n")
        let roleStatus = [level?.cardFacts ?? "", level?.cardState ?? ""].filter { !$0.isEmpty }.joined(separator: " · ")
        let roleButton = Button {
                store.activeRole = selected ? nil : role
            } label: {
                roleLabel(role, modelName: modelName, level: level, selected: selected)
            }
            .buttonStyle(.plain)
            .accessibilityLabel(Text(accessibilityName))
            .accessibilityValue(Text(roleStatus))
            .accessibilityAddTraits(selected ? .isSelected : [])
            .accessibilityIdentifier("library-change-" + roleID)
            .help(Text(roleHelp))
        return VStack(alignment: .leading, spacing: 5) {
            roleButton
            if store.info?.changed[roleID] != nil {
                Button(L("Torna al modello di Arc")) { store.reset(roleID) }
                    .buttonStyle(.link).accessibilityIdentifier("library-reset-" + roleID)
            } else if level?.canDownload == true {
                Button(L("Scarica e configura")) { store.configure(roleID) }
                    .buttonStyle(.link).accessibilityIdentifier("library-configure-" + roleID)
            }
        }
    }

    private func roleLabel(_ role: String, modelName: String, level: LocalModelRow?, selected: Bool) -> some View {
        let count = store.models.filter { $0.role == role }.count
        let facts = [level?.cardFacts, level?.cardState].compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: " · ")
        return VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 7) {
                Image(systemName: symbol(role)).foregroundStyle(selected ? Color.modelSelection : .secondary)
                Text(role).font(.system(size: 13, weight: .semibold))
                Spacer(minLength: 0)
                Text("\(count)").font(.caption.monospacedDigit()).foregroundStyle(.secondary)
            }
            Text(modelName)
                .font(.system(size: 17, weight: .semibold))
                .fixedSize(horizontal: false, vertical: true)
            Text(purpose(role)).font(.callout).foregroundStyle(.secondary)
            if !facts.isEmpty {
                Text(facts)
                    .font(.caption).foregroundStyle(.secondary)
            }
        }
        .padding(12)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .background(RoundedRectangle(cornerRadius: 6).fill(selected ? Color.modelSelection.opacity(0.06) : Color.primary.opacity(0.025)))
        .overlay(RoundedRectangle(cornerRadius: 6).stroke(selected ? Color.modelSelection : Color.primary.opacity(0.12), lineWidth: 1))
        .contentShape(Rectangle())
    }

}


struct LocalModelLibrary: View {
    @ObservedObject var store: ModelLibraryStore
    var onContentHeight: (CGFloat) -> Void = { _ in }
    @State private var order = LibraryOrder.recommended
    @State private var choosingOrder = false
    @State private var filter = LibraryFilter.all
    @State private var hoveredFilter: LibraryFilter?
    @FocusState private var focusedFilter: LibraryFilter?
    @State private var query = ""
    @State private var availableWidth: CGFloat = 0
    @State private var showMachineDetails = false
    private var activeRole: String? { store.activeRole }

    private var roleModels: [LibraryModel] {
        store.models.filter { activeRole == nil || $0.role == activeRole }
    }

    private var matching: [LibraryModel] {
        roleModels.filter { model in
            (query.isEmpty || [model.name, model.role, model.quant].contains { $0.localizedCaseInsensitiveContains(query) }) &&
            (filter == .all || (filter == .disk && store.installed.contains(model.id)) ||
             (filter == .downloads && model.offer?.downloading == true) ||
             (filter == .excluded && !model.compatible))
        }.sorted(by: order.precedes)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            LibraryRoles(store: store)
            if !store.transfers.isEmpty && filter != .downloads {
                Button {
                    store.activeRole = nil
                    query = ""
                    filter = .downloads
                } label: {
                    HStack {
                        Image(systemName: "arrow.down.circle")
                        VStack(alignment: .leading) {
                            ForEach(store.transfers) { model in
                                if let transfer = model.offer?.download {
                                    Text(model.name + " · " + (model.offer?.stateText ?? ""))
                                    Text(L10n.size(transfer.done) + " / " + L10n.size(transfer.total))
                                        .font(.caption.monospacedDigit()).foregroundStyle(.secondary)
                                }
                            }
                        }
                        Spacer()
                        Image(systemName: "chevron.right")
                    }
                    .padding(10)
                    .background(Color.modelSelection.opacity(0.08), in: RoundedRectangle(cornerRadius: 8))
                }.buttonStyle(.plain)
            }
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 18) { machine; engine }
                VStack(alignment: .leading, spacing: 5) { machine; engine }
            }
            .font(.caption).foregroundStyle(.secondary)
            DisclosureGroup(L("Questo Mac"), isExpanded: $showMachineDetails) {
                VStack(alignment: .leading, spacing: 4) {
                    if let budget = store.info?.budgetGB {
                        Text(L("Fino a \(MachineInfo.gb(budget)) per i modelli di Arc insieme: il resto resta a macOS e alle tue app."))
                    }
                    if store.info != nil { Text(MachineInfo.footnote) }
                    Text(L("llama.cpp gira dentro l’app: i modelli scaricati qui funzionano solo su questo Mac, senza account e senza internet."))
                }.font(.caption).foregroundStyle(.secondary)
            }
            if let warning = store.warning { Label(warning, systemImage: "exclamationmark.triangle").foregroundStyle(Color.modelWarning) }
            Divider()
            HStack {
                heading
                Spacer()
                if activeRole != nil {
                    Button(L("Mostra tutti i livelli")) { store.activeRole = nil }.buttonStyle(SettingsPillStyle())
                }
            }
            tools
            if matching.isEmpty {
                Label(filter == .downloads && query.isEmpty ? L("Nessun download in corso") : L("Nessun modello corrispondente"),
                      systemImage: filter == .downloads ? "arrow.down.circle" : "magnifyingglass")
                    .foregroundStyle(.secondary).padding(.vertical, 22)
            } else {
                let columnWidth: CGFloat? = availableWidth >= 730 ? min(availableWidth * 0.068, 66) : nil
                ForEach(LibraryRoles.roles, id: \.self) { role in
                    let members = matching.filter { $0.role == role }
                    if !members.isEmpty { group(role, members, columnWidth) }
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .fixedSize(horizontal: false, vertical: true)
        .background(GeometryReader { proxy in
            Color.clear.onAppear {
                availableWidth = proxy.size.width
                onContentHeight(proxy.size.height)
            }
            .onChange(of: proxy.size.width) { availableWidth = $0 }
            .onChange(of: proxy.size.height) { onContentHeight($0) }
        })
    }

    private var machine: some View { Label(store.machine, systemImage: "desktopcomputer") }
    private var engine: some View { Label(store.engine, systemImage: "cpu") }

    private var heading: some View {
        HStack(spacing: 12) {
            VStack(alignment: .leading, spacing: 2) {
                Text(activeRole.map { L("Libreria") + " · " + $0 } ?? L("Libreria dei modelli")).font(.system(size: 22, weight: .bold))
                Text("\(roleModels.count) " + L("modelli") + "  ·  \(roleModels.filter { store.installed.contains($0.id) }.count) " + L("su disco") + "  ·  \(roleModels.filter { store.loaded.contains($0.id) }.count) " + L("in memoria")).font(.callout).foregroundStyle(.secondary)
            }
        }
    }

    private var tools: some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 10) { filters; Spacer(minLength: 4); sortPicker; search.frame(width: 145) }
            VStack(alignment: .leading, spacing: 8) { filters; HStack { sortPicker; search } }
            VStack(alignment: .leading, spacing: 8) {
                Picker(L("Filtra la libreria"), selection: $filter) {
                    ForEach(LibraryFilter.allCases, id: \.self) { Text($0.title).tag($0) }
                }
                sortPicker
                search
            }
        }
    }

    private var sortPicker: some View {
        Button { choosingOrder.toggle() } label: {
            HStack(spacing: 5) {
                Label(L("Ordina"), systemImage: "arrow.up.arrow.down")
                Image(systemName: "chevron.down").font(.caption2)
            }.padding(.horizontal, 10).frame(height: 26)
                .background(Color.primary.opacity(0.045), in: Capsule())
                .overlay(Capsule().strokeBorder(Color.primary.opacity(0.15)))
        }
        .buttonStyle(.plain)
        .fixedSize().accessibilityValue(order.title).accessibilityIdentifier("library-sort")
        .popover(isPresented: $choosingOrder) {
            VStack(alignment: .leading, spacing: 2) {
                ForEach(LibraryOrder.allCases, id: \.self) { option in
                    Button {
                        order = option
                        choosingOrder = false
                    } label: {
                        HStack(spacing: 6) {
                            Image(systemName: "checkmark").opacity(order == option ? 1 : 0)
                            Text(option.title)
                            Spacer()
                        }.padding(.horizontal, 8).frame(height: 28).contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityAddTraits(order == option ? .isSelected : [])
                }
            }.padding(6).fixedSize()
                .onExitCommand { choosingOrder = false }
        }
    }

    private var filters: some View {
        HStack(spacing: 3) {
            ForEach(LibraryFilter.allCases, id: \.self) { item in
                let selected = item == filter
                Button {
                    filter = item
                } label: {
                    HStack(spacing: 6) {
                        Image(systemName: item.symbol)
                            .foregroundStyle(selected ? Color.modelSelection : .secondary)
                        Text(item.title)
                            .foregroundStyle(selected || hoveredFilter == item ? .primary : .secondary)
                    }
                    .font(.system(size: 12, weight: .semibold))
                    .padding(.horizontal, 10)
                    .frame(height: 32)
                    .background(RoundedRectangle(cornerRadius: 6).fill(
                        Color.primary.opacity(hoveredFilter == item ? 0.055 : 0)))
                    .overlay(alignment: .bottom) {
                        if selected { Capsule().fill(Color.modelSelection).frame(height: 1.5).padding(.horizontal, 8) }
                    }
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .focused($focusedFilter, equals: item)
                .onHover { inside in
                    if inside { hoveredFilter = item } else if hoveredFilter == item { hoveredFilter = nil }
                }
                .accessibilityLabel(item.title)
                .accessibilityAddTraits(selected ? .isSelected : [])
                .accessibilityIdentifier("library-filter-" + item.rawValue)
                .onMoveCommand { direction in
                    let choices = LibraryFilter.allCases
                    guard direction == .left || direction == .right,
                          let index = choices.firstIndex(of: item) else { return }
                    filter = choices[(index + (direction == .left ? -1 : 1) + choices.count) % choices.count]
                    focusedFilter = filter
                }
            }
        }
        .fixedSize()
        .accessibilityElement(children: .contain)
        .accessibilityLabel(L("Filtra la libreria"))
    }
    private var search: some View {
        HStack(spacing: 5) {
            Image(systemName: "magnifyingglass").foregroundStyle(.secondary)
            TextField(L("Cerca un modello"), text: $query).textFieldStyle(.plain)
        }
        .padding(.vertical, 5).padding(.horizontal, 8)
        .background(Color.primary.opacity(0.05), in: RoundedRectangle(cornerRadius: 6))
    }

    private func group(_ title: String, _ models: [LibraryModel], _ columnWidth: CGFloat?) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            if activeRole == nil {
                HStack(spacing: 6) {
                    Image(systemName: title == "Light" ? "bolt.fill" : title == "Medium" ? "square.stack.3d.up.fill" : "cpu.fill")
                        .foregroundStyle(.secondary)
                    Text(title).fontWeight(.semibold)
                    Text("\(models.count)").foregroundStyle(.secondary)
                    Spacer()
                }.font(.callout).padding(.bottom, 8)
            }
            VStack(alignment: .leading, spacing: 0) {
                if let columnWidth {
                    HStack(spacing: 8) {
                        Text(L("Modello")).frame(maxWidth: .infinity, alignment: .leading)
                        Text(L("Ruolo")).frame(width: 138)
                        ForEach(LibraryMetric.allCases, id: \.self) { Text($0.title).frame(width: columnWidth, alignment: .leading) }
                        Text(L("Copia locale")).frame(width: 138, alignment: .leading)
                    }.font(.caption.weight(.semibold)).foregroundStyle(.secondary)
                        .padding(.horizontal, 14).padding(.vertical, 8)
                        .background(Color.primary.opacity(0.035))
                    Divider()
                }
                ForEach(models) { model in
                    VStack(alignment: .leading, spacing: 7) {
                        if let columnWidth {
                            HStack(spacing: 8) {
                                modelTitle(model).frame(maxWidth: .infinity, alignment: .leading)
                                assignment(model).frame(width: 138)
                                ForEach(LibraryMetric.allCases, id: \.self) { metric in
                                    Text(metric.value(model)).font(.callout).monospacedDigit()
                                        .frame(width: columnWidth, alignment: .leading)
                                }
                                local(model).frame(width: 138, alignment: .leading)
                            }
                        } else {
                            modelTitle(model)
                            HStack(spacing: 8) {
                                assignment(model)
                                Spacer(minLength: 0)
                                local(model).frame(width: 138, alignment: .leading)
                            }
                            HStack(alignment: .top, spacing: 4) {
                                ForEach(LibraryMetric.allCases, id: \.self) { metric in
                                    VStack(alignment: .leading, spacing: 1) {
                                        Text(metric.title).font(.caption2).foregroundStyle(.secondary)
                                        Text(metric.value(model)).font(.callout).monospacedDigit()
                                    }.frame(maxWidth: .infinity, alignment: .leading)
                                }
                            }
                        }
                        if let note = model.note {
                            Text(note).font(.caption).foregroundStyle(Color.modelWarning)
                        }
                        if let offer = model.offer, offer.download?.state == "failed" {
                            Text(offer.stateText).font(.caption).foregroundStyle(Color.modelWarning)
                        }
                    }.padding(.horizontal, 14).padding(.vertical, 11)
                    if model.id != models.last?.id { Divider().padding(.horizontal, 14) }
                }
            }.background(Color(nsColor: .controlBackgroundColor).opacity(0.7), in: RoundedRectangle(cornerRadius: 9))
                .clipShape(RoundedRectangle(cornerRadius: 9))
                .overlay(RoundedRectangle(cornerRadius: 9).strokeBorder(Color.primary.opacity(0.095)))
        }
    }

    private func modelTitle(_ model: LibraryModel) -> some View {
        let title = Text(model.name).font(.system(size: 13, weight: .semibold))
            .lineLimit(1).fixedSize(horizontal: true, vertical: false)
        return HStack(spacing: 2) {
            ViewThatFits(in: .horizontal) {
                title
                ScrollView(.horizontal, showsIndicators: false) { title }
                    .frame(height: 22)
            }
            .help(model.name)
            ModelInfoButton(model: model, pairing: store.pairingSummary(for: model))
                .fixedSize()
        }
    }

    @ViewBuilder private func assignment(_ model: LibraryModel) -> some View {
        if store.selected[model.role] == model.id {
            HStack(spacing: 5) {
                Image(systemName: "checkmark").accessibilityHidden(true)
                Text(model.role)
            }
                .font(.system(size: 11, weight: .semibold)).lineLimit(1).minimumScaleFactor(0.9)
                .foregroundStyle(Color.modelSelection)
                .frame(width: 118, height: 26)
                .background(Color.modelSelection.opacity(0.08), in: Capsule())
                .overlay(Capsule().strokeBorder(Color.modelSelection.opacity(0.15)))
                .accessibilityElement(children: .ignore)
                .accessibilityLabel(L("Assegnato a") + " " + model.role)
                .help(L("Assegnato a") + " " + model.role)
        } else if model.compatible, let offer = model.offer, !offer.downloading {
            Button { store.select(model) } label: {
                Text(L("Usa come") + " " + levelName(offer.target))
                    .font(.caption.weight(.medium)).frame(width: 118, height: 26)
                    .background(Color.primary.opacity(0.045), in: Capsule())
                    .overlay(Capsule().strokeBorder(Color.primary.opacity(0.17)))
                    .contentShape(Rectangle())
            }
                .buttonStyle(.plain)
                .help(store.installed.contains(model.id) ? L("Scegli questo modello") : L("Scarica e scegli questo modello"))
                .accessibilityIdentifier("library-action-" + model.id)
        } else if !model.compatible {
            CompatibilityNotice(model: model)
        }
    }

    private func local(_ model: LibraryModel) -> some View {
        HStack(spacing: 2) {
            if model.offer?.downloading != true {
                if store.loaded.contains(model.id) {
                    HStack(spacing: 5) {
                        Circle().fill(Color(red: 0.46, green: 0.73, blue: 0.57)).frame(width: 6, height: 6)
                        Text(L("In memoria"))
                    }
                } else if store.installed.contains(model.id) {
                    Label(L("Su disco"), systemImage: "internaldrive").foregroundStyle(.secondary)
                } else {
                    Text(L("Da scaricare")).foregroundStyle(.secondary)
                }
                Spacer(minLength: 0)
            }
            if model.compatible || store.installed.contains(model.id) {
                LibraryAction(model: model, store: store)
            }
        }.font(.caption)
    }
}

private struct ModelInfoButton: View {
    let model: LibraryModel
    let pairing: String
    @State private var open = false

    var body: some View {
        Button { open.toggle() } label: {
            Image(systemName: "info.circle").font(.system(size: 13))
                .frame(width: 26, height: 28).contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .foregroundStyle(.secondary)
        .accessibilityLabel(L("Dettagli del modello") + ": " + model.name)
        .accessibilityIdentifier("library-info-" + model.id)
        .help(L("Dettagli del modello"))
        .popover(isPresented: $open) {
            VStack(alignment: .leading, spacing: 8) {
                Text(model.name).font(.headline)
                let about = model.offer.map { catalogText($0.about) } ?? ""
                if !about.isEmpty { Text(about) }
                Divider()
                if let fits = model.fits {
                    Label(fits ? L("Ci sta sul tuo Mac") : model.reason,
                          systemImage: fits ? "checkmark.circle" : "exclamationmark.triangle")
                        .foregroundStyle(fits ? Color.modelSelection : Color.modelWarning)
                }
                if !pairing.isEmpty && pairing != about { Text(pairing) }
                if let offer = model.offer {
                    let badges = offer.badges.filter { $0 != "Ci sta sul tuo Mac" && $0 != "Troppo grande per questo Mac" } // i18n: keep raw catalog keys for comparison; fit is rendered above.
                    if !badges.isEmpty { Text(badges.map(catalogText).joined(separator: " · ")) }
                    if !offer.params.isEmpty { LabeledContent(L("Parametri"), value: catalogText(offer.params)) }
                    if !offer.license.isEmpty { LabeledContent(L("Licenza"), value: offer.license) }
                }
                if model.isDefault { Text(L("Predefinito")).fontWeight(.semibold) }
                if let url = URL(string: "https://artificialanalysis.ai/models") {
                    Link(destination: url) {
                        Label(L("Classifica Artificial Analysis"), systemImage: "arrow.up.right.square")
                    }
                }
                if let note = model.note { Text(note).foregroundStyle(Color.modelWarning) }
            }
            .font(.callout).fixedSize(horizontal: false, vertical: true)
            .padding(16).frame(width: 304, alignment: .leading)
            .onExitCommand { open = false }
        }
    }
}

private struct CompatibilityNotice: View {
    let model: LibraryModel
    @State private var showReason = false

    var body: some View {
        Button {
            showReason.toggle()
        } label: {
            HStack(spacing: 4) {
                Image(systemName: "exclamationmark.triangle")
                Text(L("Incompatibile"))
                Image(systemName: "info.circle")
            }
            .font(.caption).lineLimit(1).fixedSize()
            .foregroundStyle(Color.modelWarning)
        }
        .buttonStyle(.plain)
        .accessibilityLabel(L("Compatibilità") + ": " + model.name)
        .popover(isPresented: $showReason, arrowEdge: .trailing) {
            VStack(alignment: .leading, spacing: 6) {
                Text(L("Memoria per i modelli")).font(.headline)
                Text(model.reason).font(.body).fixedSize(horizontal: false, vertical: true)
            }
            .padding(14)
            .frame(width: 260, alignment: .leading)
        }
    }
}

enum LibraryOrder: CaseIterable {
    case recommended, name, size

    var title: String {
        switch self {
        case .recommended: return L("Consigliati per questo Mac")
        case .name: return L("Nome A–Z")
        case .size: return L("Dimensione download")
        }
    }

    func precedes(_ lhs: LibraryModel, _ rhs: LibraryModel) -> Bool {
        switch self {
        case .recommended:
            func priority(_ model: LibraryModel) -> (Int, Int) {
                let fit = model.fits == true ? 0 : (model.fits == nil ? 1 : 2)
                return (fit, model.offer?.recommended == true ? 0 : 1)
            }
            // Stable ties keep the engine's capability order, followed by catalog-only offers.
            return priority(lhs) < priority(rhs)
        case .name:
            return lhs.name.localizedStandardCompare(rhs.name) == .orderedAscending
        case .size:
            func bytes(_ model: LibraryModel) -> Int64 {
                if let size = model.offer?.size, size > 0 { return size }
                if let size = model.choice?.diskBytes, size > 0 { return size }
                return .max
            }
            return bytes(lhs) < bytes(rhs)
        }
    }
}

private enum LibraryFilter: String, CaseIterable {
    case all = "All models", disk = "On disk", downloads = "Downloading", excluded = "Incompatible"
    var title: String { switch self { case .all: return L("Tutti i modelli"); case .disk: return L("Su disco"); case .downloads: return L("In download"); case .excluded: return L("Incompatibili") } }
    var symbol: String {
        switch self {
        case .all: return "square.grid.2x2"
        case .disk: return "internaldrive"
        case .downloads: return "arrow.down.circle"
        case .excluded: return "exclamationmark.triangle"
        }
    }
}

private enum LibraryMetric: String, CaseIterable {
    case ram = "RAM", disk = "Disk", context = "Context", quant = "Quant."
    var title: String { switch self { case .ram: return "RAM"; case .disk: return L("Disco"); case .context: return L("Contesto"); case .quant: return "Quant." } }
    func value(_ m: LibraryModel) -> String {
        switch self { case .ram: return m.ram; case .disk: return m.disk; case .context: return m.context; case .quant: return m.quant }
    }
}
