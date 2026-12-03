import AppKit
import UniformTypeIdentifiers

struct PaperBlock: Codable {
    var kind: String
    var title = ""
    var text = ""
    var key = ""
    var enabled = true
}

struct PaperReference: Codable {
    var id: String
    var authors = ""
    var year = ""
    var title = ""
    var kind = "journal"
    var publication = ""
    var details = ""
    var url = ""
    var accessed = ""
}

struct PaperContributor: Codable {
    var name: String
    var affiliations: [String]
    var orcid: String?
    var credit_roles: [String]
}

struct Draft: Codable {
    var format: String
    var project_sha256: String?
    var analysis_sha256: String?
    var citation_style: String?
    var study_area_sha256: String?
    var title: String
    var author: String
    var affiliation: String
    var authors: [PaperContributor]?
    var highlights: [String]?
    var plain_language_summary: String?
    var keywords: String
    var blocks: [PaperBlock]
    var references: [PaperReference]
}

struct Template: Codable {
    var manuscript: Draft
    var available_blocks: [PaperBlock]
}

struct EditorError: LocalizedError {
    let errorDescription: String?
    init(_ message: String) { errorDescription = message }
}

func writeDraft(_ draft: Draft, to url: URL) throws {
    let encoder = JSONEncoder()
    encoder.outputFormatting = [.prettyPrinted, .sortedKeys, .withoutEscapingSlashes]
    try encoder.encode(draft).write(to: url, options: .atomic)
}

@MainActor
final class Editor: NSObject, NSTableViewDataSource, NSTableViewDelegate, NSWindowDelegate, NSTextViewDelegate, NSTextFieldDelegate {
    private let window = NSWindow(
        contentRect: NSRect(x: 0, y: 0, width: 1040, height: 720),
        styleMask: [.titled, .closable, .miniaturizable, .resizable],
        backing: .buffered, defer: false)
    private let table = NSTableView()
    private let titleInput = NSTextField(string: "")
    private let authorInput = NSTextField(string: "")
    private let affiliationInput = NSTextField(string: "")
    private let keywordsInput = NSTextField(string: "")
    private let blockTitle = NSTextField(string: "")
    private let blockKey = NSTextField(string: "")
    private let body = NSTextView()
    private let kindLabel = NSTextField(labelWithString: "")
    private let keyLabel = NSTextField(labelWithString: "")
    private let bodyLabel = NSTextField(labelWithString: "Block text")
    private let blockEnabled = NSButton(checkboxWithTitle: "Include in export", target: nil, action: nil)
    private let addMenu = NSPopUpButton()
    private let citationsMenu = NSPopUpButton()
    private let up = NSButton(title: "Move up", target: nil, action: nil)
    private let down = NSButton(title: "Move down", target: nil, action: nil)
    private let remove = NSButton(title: "Remove block", target: nil, action: nil)
    private let browse = NSButton(title: "Choose file…", target: nil, action: nil)
    private let exportMenu = NSPopUpButton()
    private let export = NSButton(title: "Export manuscript…", target: nil, action: nil)
    private let audit = NSButton(title: "Check prose…", target: nil, action: nil)
    private let status = NSTextField(labelWithString: "")
    private let available: [PaperBlock]
    private let companion: URL
    private let work: URL
    private var draft: Draft
    private var active = -1
    private var changed = false
    private var busy = false
    private var updating = false
    private var exportLog: FileHandle?

    private struct ProseReport: Decodable {
        struct Warning: Decodable {
            let line: Int
            let kind: String
            let text: String
        }
        let warnings: [Warning]
    }

    private static let kinds: [(String, String)] = [
        ("Section", "section"), ("Text", "text"), ("Web link", "link"),
        ("Attach file", "attachment"), ("Custom table", "custom_table"),
        ("Custom equation", "custom_equation"),
    ]

    init(template: Template, companion: URL, work: URL) {
        self.draft = template.manuscript
        self.available = template.available_blocks
        self.companion = companion
        self.work = work
        super.init()
    }

    func show() {
        window.title = "Palikoi Research Manuscript"
        window.minSize = NSSize(width: 860, height: 620)
        window.delegate = self
        window.isReleasedWhenClosed = false

        let heading = NSTextField(labelWithString: "Research manuscript")
        heading.font = .systemFont(ofSize: 23, weight: .semibold)
        let guide = NSTextField(labelWithString: "Cite Them Right Harvard")
        guide.textColor = .secondaryLabelColor
        let header = horizontal([vertical([heading, guide], spacing: 3), NSView(),
                                 button("Open layout…", #selector(openLayout)),
                                 button("Save layout…", #selector(saveLayout))])

        configureTable()
        let shortlist = NSScrollView()
        shortlist.documentView = table
        shortlist.hasVerticalScroller = true
        shortlist.borderType = .bezelBorder
        let listing = NSTextField(labelWithString: "Manuscript blocks")
        listing.font = .systemFont(ofSize: 13, weight: .semibold)
        addMenu.addItems(withTitles: Self.kinds.map(\.0) + available.map { "Insert " + $0.title })
        addMenu.setAccessibilityLabel("Block type or linked evidence")
        addMenu.widthAnchor.constraint(lessThanOrEqualToConstant: 166).isActive = true
        let addRow = horizontal([addMenu, button("Add block", #selector(addBlock))])
        addRow.setHuggingPriority(.defaultLow, for: .horizontal)
        up.target = self; up.action = #selector(moveUp)
        down.target = self; down.action = #selector(moveDown)
        remove.target = self; remove.action = #selector(deleteBlock)
        let sidebar = vertical([listing, shortlist, addRow, horizontal([up, down]), remove], spacing: 8)

        let metadata = vertical([
            field("Paper title", titleInput), field("Authors", authorInput),
            field("Affiliation", affiliationInput), field("Keywords", keywordsInput),
        ], spacing: 6)
        blockEnabled.target = self; blockEnabled.action = #selector(markChange)
        let row = horizontal([kindLabel, NSView(), blockEnabled])
        blockKey.delegate = self
        browse.target = self; browse.action = #selector(chooseFile)
        let targetRow = horizontal([keyLabel, blockKey, browse])
        keyLabel.widthAnchor.constraint(equalToConstant: 86).isActive = true
        blockKey.setAccessibilityLabel("Block data or link")
        body.isRichText = false
        body.isAutomaticQuoteSubstitutionEnabled = false
        body.isAutomaticDashSubstitutionEnabled = false
        body.isAutomaticLinkDetectionEnabled = false
        body.font = .systemFont(ofSize: 14)
        body.textContainerInset = NSSize(width: 7, height: 7)
        body.isVerticallyResizable = true
        body.isHorizontallyResizable = false
        body.textContainer?.widthTracksTextView = true
        body.autoresizingMask = [.width]
        body.setAccessibilityLabel("Block text")
        body.delegate = self
        let prose = NSScrollView()
        prose.borderType = .bezelBorder
        prose.hasVerticalScroller = true
        prose.documentView = body
        prose.heightAnchor.constraint(greaterThanOrEqualToConstant: 143).isActive = true
        citationsMenu.setAccessibilityLabel("Citation source")
        citationsMenu.widthAnchor.constraint(lessThanOrEqualToConstant: 280).isActive = true
        let citing = horizontal([citationsMenu, button("Insert citation…", #selector(insertCitation)),
                                button("Edit source…", #selector(editSource)), button("Add source…", #selector(addSource))])
        let right = vertical([metadata, NSBox.separator(), row, field("Block title", blockTitle),
                              targetRow, bodyLabel, prose, citing], spacing: 8)
        let content = horizontal([sidebar, right])
        content.alignment = .top
        content.spacing = 21
        sidebar.widthAnchor.constraint(equalToConstant: 268).isActive = true

        exportMenu.addItems(withTitles: ["Word and PDF", "Word document", "PDF document"])
        exportMenu.setAccessibilityLabel("Export format")
        export.target = self; export.action = #selector(exportPaper)
        export.keyEquivalent = "\r"
        let hint = "Changes stay in your layout until you export."
        status.stringValue = hint
        status.textColor = .secondaryLabelColor
        status.lineBreakMode = .byTruncatingTail
        audit.target = self
        audit.action = #selector(checkProse)
        let footer = horizontal([status, NSView(), audit, exportMenu, export])
        let root = vertical([header, NSBox.separator(), content, NSBox.separator(), footer], spacing: 14)
        let container = NSView()
        root.translatesAutoresizingMaskIntoConstraints = false
        container.addSubview(root)
        window.contentView = container

        NSLayoutConstraint.activate([
            root.leadingAnchor.constraint(equalTo: container.leadingAnchor, constant: 22),
            root.trailingAnchor.constraint(equalTo: container.trailingAnchor, constant: -22),
            root.topAnchor.constraint(equalTo: container.topAnchor, constant: 20),
            root.bottomAnchor.constraint(equalTo: container.bottomAnchor, constant: -20),
            sidebar.heightAnchor.constraint(equalTo: content.heightAnchor),
            right.heightAnchor.constraint(equalTo: content.heightAnchor),
            shortlist.heightAnchor.constraint(greaterThanOrEqualToConstant: 180),
        ])

        let menu = NSMenu()
        let appItem = NSMenuItem()
        let appMenu = NSMenu()
        let quit = appMenu.addItem(withTitle: "Close Manuscript Editor", action: #selector(closeWindow), keyEquivalent: "q")
        quit.target = self
        appItem.submenu = appMenu
        menu.addItem(appItem)

        let file = NSMenu(title: "File")
        file.addItem(withTitle: "Open Layout…", action: #selector(openLayout), keyEquivalent: "o").target = self
        file.addItem(withTitle: "Save Layout…", action: #selector(saveLayout), keyEquivalent: "s").target = self
        file.addItem(.separator())
        file.addItem(withTitle: "Close Window", action: #selector(closeWindow), keyEquivalent: "w").target = self
        menu.addItem(withTitle: "File", action: nil, keyEquivalent: "").submenu = file

        let edit = NSMenu(title: "Edit")
        edit.addItem(withTitle: "Cut", action: #selector(NSText.cut(_:)), keyEquivalent: "x")
        edit.addItem(withTitle: "Copy", action: #selector(NSText.copy(_:)), keyEquivalent: "c")
        edit.addItem(withTitle: "Paste", action: #selector(NSText.paste(_:)), keyEquivalent: "v")
        edit.addItem(withTitle: "Select All", action: #selector(NSText.selectAll(_:)), keyEquivalent: "a")
        menu.addItem(withTitle: "Edit", action: nil, keyEquivalent: "").submenu = edit
        NSApp.mainMenu = menu

        populateDraft()
        window.center()
        window.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
    }

    private func horizontal(_ views: [NSView]) -> NSStackView {
        let stack = NSStackView(views: views)
        stack.orientation = .horizontal
        stack.alignment = .centerY
        stack.spacing = 8
        return stack
    }

    private func vertical(_ views: [NSView], spacing: CGFloat) -> NSStackView {
        let stack = NSStackView(views: views)
        stack.orientation = .vertical
        stack.alignment = .leading
        stack.spacing = spacing
        for view in views {
            view.widthAnchor.constraint(equalTo: stack.widthAnchor,
                constant: 0).isActive = true
        }
        return stack
    }

    private func field(_ title: String, _ control: NSTextField) -> NSStackView {
        let label = NSTextField(labelWithString: title)
        label.widthAnchor.constraint(equalToConstant: 86).isActive = true
        control.setAccessibilityLabel(title)
        control.delegate = self
        control.setContentHuggingPriority(.defaultLow, for: .horizontal)
        return horizontal([label, control])
    }

    private func button(_ title: String, _ action: Selector) -> NSButton {
        NSButton(title: title, target: self, action: action)
    }

    private func configureTable() {
        let column = NSTableColumn(identifier: .init("Outline"))
        table.addTableColumn(column)
        table.headerView = nil
        table.rowHeight = 29
        table.usesAlternatingRowBackgroundColors = true
        table.setAccessibilityLabel("Manuscript outline")
        table.columnAutoresizingStyle = .lastColumnOnlyAutoresizingStyle
        table.delegate = self
        table.dataSource = self
    }

    func numberOfRows(in tableView: NSTableView) -> Int { draft.blocks.count }

    func tableView(_ tableView: NSTableView, viewFor tableColumn: NSTableColumn?, row: Int) -> NSView? {
        let block = draft.blocks[row]
        let label = NSTextField(labelWithString: block.title.isEmpty ? labelFor(block.kind) : block.title)
        label.font = block.kind == "section" ? .systemFont(ofSize: 12, weight: .semibold) : .systemFont(ofSize: 12)
        label.textColor = block.enabled ? .labelColor : .tertiaryLabelColor
        label.lineBreakMode = .byTruncatingTail
        label.setAccessibilityLabel(label.stringValue)
        return label
    }

    func tableViewSelectionDidChange(_ notification: Notification) {
        guard !updating else { return }
        commit()
        showBlock(table.selectedRow)
    }

    private func labelFor(_ kind: String) -> String {
        switch kind {
        case "table": return "Linked evidence table"
        case "equation": return "Linked model equation"
        case "figure": return "Linked figure"
        default: return Self.kinds.first { $0.1 == kind }?.0 ?? "Block"
        }
    }

    private func populateDraft() {
        titleInput.stringValue = draft.title
        authorInput.stringValue = draft.author
        affiliationInput.stringValue = draft.affiliation
        keywordsInput.stringValue = draft.keywords
        refreshCitations()
        select(draft.blocks.isEmpty ? -1 : 0)
    }

    private func select(_ index: Int) {
        updating = true
        table.reloadData()
        if draft.blocks.indices.contains(index) {
            table.selectRowIndexes(IndexSet(integer: index), byExtendingSelection: false)
            table.scrollRowToVisible(index)
        } else {
            table.deselectAll(nil)
        }
        updating = false
        showBlock(index)
    }

    private func showBlock(_ index: Int) {
        updating = true
        active = index
        let block = draft.blocks.indices.contains(index) ? draft.blocks[index] : nil
        blockTitle.stringValue = block?.title ?? ""
        body.string = block?.text ?? ""
        blockKey.stringValue = block?.key ?? ""
        kindLabel.stringValue = block.map { labelFor($0.kind) } ?? "Select a block"
        blockEnabled.state = block?.enabled == true ? .on : .off
        blockTitle.isEnabled = block != nil
        blockEnabled.isEnabled = block != nil
        body.isEditable = block != nil
        up.isEnabled = index > 0
        down.isEnabled = index >= 0 && index + 1 < draft.blocks.count
        remove.isEnabled = block != nil
        let kind = block?.kind ?? ""
        let keyed = ["link", "attachment", "custom_equation"].contains(kind)
        keyLabel.stringValue = kind == "link" ? "URL" : kind == "attachment" ? "Source file" : "LaTeX"
        keyLabel.isHidden = !keyed
        blockKey.isHidden = !keyed
        browse.isHidden = kind != "attachment"
        bodyLabel.stringValue = kind == "custom_table" ? "Table with tab-separated columns" : "Block text or caption"
        updating = false
    }

    private func commit() {
        draft.title = titleInput.stringValue
        draft.author = authorInput.stringValue
        draft.affiliation = affiliationInput.stringValue
        draft.keywords = keywordsInput.stringValue
        guard draft.blocks.indices.contains(active) else { return }
        draft.blocks[active].title = blockTitle.stringValue
        draft.blocks[active].text = body.string
        draft.blocks[active].key = blockKey.stringValue
        draft.blocks[active].enabled = blockEnabled.state == .on
    }

    @objc func markChange() {
        guard !updating else { return }
        changed = true
        window.isDocumentEdited = true
        commit()
        if draft.blocks.indices.contains(active) {
            table.reloadData(forRowIndexes: IndexSet(integer: active), columnIndexes: IndexSet(integer: 0))
        }
    }

    func controlTextDidChange(_ obj: Notification) { markChange() }
    func textDidChange(_ notification: Notification) { markChange() }

    @objc private func addBlock() {
        commit()
        let selection = addMenu.indexOfSelectedItem
        guard selection >= 0 else { return }
        let block: PaperBlock
        if selection < Self.kinds.count {
            let kind = Self.kinds[selection].1
            block = PaperBlock(kind: kind, text: kind == "custom_table" ? "Parameter\tValue\n" : "")
        } else {
            block = available[selection - Self.kinds.count]
        }
        let row = min(active + 1, draft.blocks.count)
        draft.blocks.insert(block, at: row)
        select(row)
        markChange()
        window.makeFirstResponder(block.kind == "custom_table" ? body : blockTitle)
    }

    @objc private func moveUp() { move(-1) }
    @objc private func moveDown() { move(1) }
    private func move(_ step: Int) {
        let next = active + step
        guard draft.blocks.indices.contains(active), draft.blocks.indices.contains(next) else { return }
        commit()
        draft.blocks.swapAt(active, next)
        select(next)
        markChange()
    }

    @objc private func deleteBlock() {
        guard draft.blocks.indices.contains(active) else { return }
        commit()
        let removed = active
        draft.blocks.remove(at: removed)
        select(min(removed, draft.blocks.count - 1))
        markChange()
    }

    @objc private func chooseFile() {
        let panel = NSOpenPanel()
        panel.title = "Choose a supplemental file"
        panel.canChooseDirectories = false
        panel.canChooseFiles = true
        guard panel.runModal() == .OK, let file = panel.url else { return }
        blockKey.stringValue = file.path
        if blockTitle.stringValue.isEmpty { blockTitle.stringValue = file.lastPathComponent }
        markChange()
    }

    private func refreshCitations() {
        let previous = citationsMenu.indexOfSelectedItem
        citationsMenu.removeAllItems()
        citationsMenu.addItems(withTitles: draft.references.map {
            let name = $0.authors.components(separatedBy: ";").first?.trimmingCharacters(in: .whitespaces) ?? ""
            let date = $0.year.isEmpty ? "no date" : $0.year
            return name.isEmpty ? $0.title : "\(name) · \(date) · \($0.title)"
        })
        if draft.references.indices.contains(previous) { citationsMenu.selectItem(at: previous) }
    }

    @objc private func insertCitation() {
        let index = citationsMenu.indexOfSelectedItem
        guard draft.blocks.indices.contains(active), draft.references.indices.contains(index) else { return }
        if draft.blocks[active].kind == "custom_table" {
            note("Place citations in a text block next to a custom table.")
            return
        }
        let alert = NSAlert()
        alert.messageText = "Insert author–date citation"
        alert.informativeText = "Enter a page, table, figure, or paragraph locator when needed."
        alert.addButton(withTitle: "Insert citation")
        alert.addButton(withTitle: "Cancel")
        let locator = NSTextField(frame: NSRect(x: 0, y: 0, width: 380, height: 24))
        locator.placeholderString = "e.g. p. 52 or Table B.4"
        locator.setAccessibilityLabel("Citation locator")
        alert.accessoryView = locator
        guard alert.runModal() == .alertFirstButtonReturn else { return }
        let position = locator.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !position.contains("]]"), !position.contains("[[") else { note("Use plain text for the citation locator."); return }
        let tag = "[[\(draft.references[index].id)" + (position.isEmpty ? "" : "|\(position)") + "]]"
        window.makeFirstResponder(body)
        let storage = body.string as NSString
        let at = body.selectedRange()
        let before = at.location > 0 && at.location <= storage.length
            ? storage.substring(with: NSRange(location: at.location - 1, length: 1)) : ""
        let prefix = before.isEmpty || before.allSatisfy(\.isWhitespace) ? "" : " "
        body.insertText(prefix + tag, replacementRange: at)
        markChange()
    }

    @objc private func addSource() { sourceEditor(nil) }
    @objc private func editSource() {
        let index = citationsMenu.indexOfSelectedItem
        if draft.references.indices.contains(index) { sourceEditor(index) }
    }

    private func sourceEditor(_ index: Int?) {
        let reserved = Set(draft.references.map(\.id))
        var count = 1
        while reserved.contains("author-\(count)") { count += 1 }
        let current = index.map { draft.references[$0] } ?? PaperReference(id: "author-\(count)")
        let types = ["journal", "thesis", "dataset", "book", "software", "web"]
        let selector = NSPopUpButton()
        selector.addItems(withTitles: types.map(\.localizedCapitalized))
        selector.selectItem(at: types.firstIndex(of: current.kind) ?? 0)
        selector.setAccessibilityLabel("Reference kind")
        let entries: [(String, String, String)] = [
            ("Authors", current.authors, "Surname, I.; Surname, I. or an organisation"),
            ("Year", current.year, "Four digits, or leave blank"),
            ("Title", current.title, ""),
            ("Publication", current.publication, "Journal, publisher, repository, or institution"),
            ("Details", current.details, "Volume, issue, pages, article or report number"),
            ("DOI or URL", current.url, "https://doi.org/…"),
            ("Accessed", current.accessed, "e.g. 2 December 2026"),
        ]
        let inputs = entries.map { entry in
            let control = NSTextField(string: entry.1)
            control.placeholderString = entry.2
            return control
        }
        let form = vertical([selector] + zip(entries, inputs).map { field($0.0.0, $0.1) }, spacing: 8)
        for input in inputs { input.delegate = nil }
        form.translatesAutoresizingMaskIntoConstraints = false
        let wrapper = NSView(frame: NSRect(x: 0, y: 0, width: 485, height: 248))
        wrapper.addSubview(form)
        NSLayoutConstraint.activate([
            form.topAnchor.constraint(equalTo: wrapper.topAnchor),
            form.leadingAnchor.constraint(equalTo: wrapper.leadingAnchor),
            form.trailingAnchor.constraint(equalTo: wrapper.trailingAnchor),
        ])
        let alert = NSAlert()
        alert.messageText = index == nil ? "Add reference" : "Edit reference"
        alert.informativeText = "This record is available to all blocks. Only cited records appear in the paper."
        alert.addButton(withTitle: "Save reference")
        alert.addButton(withTitle: "Cancel")
        if index != nil { alert.addButton(withTitle: "Remove reference") }
        alert.accessoryView = wrapper
        let response = alert.runModal()
        if response == .alertThirdButtonReturn, let index {
            let token = draft.references[index].id
            guard !draft.blocks.contains(where: {
                ["[[\(token)]]", "[[\(token)|", "[[!\(token)]]", "[[!\(token)|"].contains(where: $0.text.contains)
            }) else { note("Remove this source’s citations from the blocks first."); return }
            draft.references.remove(at: index)
        } else if response == .alertFirstButtonReturn {
            let values = inputs.map { $0.stringValue.trimmingCharacters(in: .whitespacesAndNewlines) }
            guard !values[2].isEmpty else { note("A reference needs a title."); return }
            let url = values[5].hasPrefix("10.") ? "https://doi.org/" + values[5] : values[5]
            let record = PaperReference(id: current.id, authors: values[0], year: values[1], title: values[2],
                                        kind: types[selector.indexOfSelectedItem], publication: values[3],
                                        details: values[4], url: url, accessed: values[6])
            if let index { draft.references[index] = record } else { draft.references.append(record) }
        } else { return }
        refreshCitations()
        if response == .alertFirstButtonReturn {
            citationsMenu.selectItem(at: index ?? draft.references.count - 1)
        }
        markChange()
    }

    @objc private func openLayout() {
        guard confirmDiscard() else { return }
        let panel = NSOpenPanel()
        panel.title = "Open manuscript layout"
        panel.allowedContentTypes = [.json]
        guard panel.runModal() == .OK, let url = panel.url else { return }
        do {
            guard try url.resourceValues(forKeys: [.fileSizeKey]).fileSize ?? 0 <= 8_000_000 else {
                throw EditorError("Choose a layout of at most 8 MB.")
            }
            var incoming = try JSONDecoder().decode(Draft.self, from: Data(contentsOf: url))
            let compatibleFormats = ["palikoi-manuscript/1", "mantlume-manuscript/1"]
            guard incoming.project_sha256 == draft.project_sha256,
                  incoming.analysis_sha256 == draft.analysis_sha256,
                  incoming.study_area_sha256 == draft.study_area_sha256,
                  compatibleFormats.contains(incoming.format) else {
                throw EditorError("This layout belongs to a different verified project.")
            }
            incoming.format = draft.format
            for index in incoming.blocks.indices where incoming.blocks[index].kind == "attachment" {
                let path = incoming.blocks[index].key
                if !path.hasPrefix("/"), !path.isEmpty {
                    guard path == URL(fileURLWithPath: path).lastPathComponent else {
                        throw EditorError("An archived attachment must be beside its saved layout.")
                    }
                    incoming.blocks[index].key = url.deletingLastPathComponent().appendingPathComponent(path).path
                }
            }
            draft = incoming
            populateDraft()
            clean("Manuscript layout opened.")
        } catch { note(error.localizedDescription) }
    }

    @objc private func saveLayout() {
        commit()
        let panel = NSSavePanel()
        panel.title = "Save editable manuscript layout"
        panel.nameFieldStringValue = "manuscript.json"
        panel.allowedContentTypes = [.json]
        guard panel.runModal() == .OK, let url = panel.url else { return }
        do {
            try writeDraft(draft, to: url)
            clean("Manuscript layout saved.")
            verifyProse(showDetails: false)
        } catch { note(error.localizedDescription) }
    }

    @objc private func checkProse() {
        verifyProse(showDetails: true)
    }

    private func verifyProse(showDetails: Bool) {
        guard audit.isEnabled else { return }
        commit()
        let snapshot = work.appendingPathComponent("prose-review-layout.json")
        let outlet = work.appendingPathComponent("prose-review-output.json")
        let errors = work.appendingPathComponent("prose-review.log")
        do {
            try writeDraft(draft, to: snapshot)
            let snapshotBytes = try Data(contentsOf: snapshot)
            try Data().write(to: outlet, options: .atomic)
            try Data().write(to: errors, options: .atomic)
            let output = try FileHandle(forWritingTo: outlet)
            let log = try FileHandle(forWritingTo: errors)
            let check = Process()
            check.executableURL = companion
            check.arguments = ["verify-layout", work.appendingPathComponent("evidence.json").path, snapshot.path]
            check.standardOutput = output
            check.standardError = log
            check.terminationHandler = { [weak self] process in
                try? output.close()
                try? log.close()
                let code = process.terminationStatus
                DispatchQueue.main.async {
                    guard let self else { return }
                    self.audit.isEnabled = true
                    do {
                        self.commit()
                        try writeDraft(self.draft, to: snapshot)
                        guard try Data(contentsOf: snapshot) == snapshotBytes else {
                            self.status.stringValue = "The prose has changed. Check the current draft."
                            return
                        }
                        guard code == 0 else {
                            let reason = try String(contentsOf: errors, encoding: .utf8)
                            throw EditorError(reason)
                        }
                        let report = try JSONDecoder().decode(ProseReport.self, from: Data(contentsOf: outlet))
                        self.showProse(report, details: showDetails)
                    } catch {
                        self.status.stringValue = "Prose check could not complete."
                        if showDetails { self.note(error.localizedDescription) }
                    }
                }
            }
            try check.run()
            audit.isEnabled = false
            if showDetails { status.stringValue = "Checking prose against verified evidence…" }
        } catch { note(error.localizedDescription) }
    }

    private func showProse(_ report: ProseReport, details: Bool) {
        let count = report.warnings.count
        status.stringValue = count == 0 ? "Prose checks passed." : "Prose needs review · \(count) warnings"
        guard details, count > 0 else { return }
        let alert = NSAlert()
        alert.messageText = status.stringValue
        let lines = report.warnings.map {
            let position = $0.line > 0 ? "Line \($0.line)" : "Manuscript"
            return "\(position) · \($0.kind.replacingOccurrences(of: "-", with: " ")) · \($0.text)"
        }
        let scroll = NSScrollView(frame: NSRect(x: 0, y: 0, width: 580, height: 220))
        let reportView = NSTextView(frame: scroll.bounds)
        reportView.isEditable = false
        reportView.string = lines.joined(separator: "\n\n")
        reportView.setAccessibilityLabel("Prose verification warnings")
        scroll.documentView = reportView
        scroll.hasVerticalScroller = true
        alert.accessoryView = scroll
        alert.addButton(withTitle: "Done")
        alert.beginSheetModal(for: window)
    }

    private func clean(_ message: String) {
        changed = false
        window.isDocumentEdited = false
        status.stringValue = message
    }

    private func note(_ message: String) {
        let alert = NSAlert()
        alert.messageText = "Research manuscript"
        alert.informativeText = message
        alert.runModal()
    }

    @objc private func exportPaper() {
        guard !busy else { return }
        commit()
        let panel = NSSavePanel()
        panel.title = "Choose a new manuscript bundle folder"
        panel.message = "The folder will contain the selected documents and their evidence."
        panel.nameFieldStringValue = "Palikoi Manuscript"
        panel.canCreateDirectories = true
        guard panel.runModal() == .OK, let destination = panel.url else { return }
        let snapshot = work.appendingPathComponent("manuscript.json")
        let log = work.appendingPathComponent("export.log")
        do {
            try writeDraft(draft, to: snapshot)
            try Data().write(to: log, options: .atomic)
            let handle = try FileHandle(forWritingTo: log)
            let outputType = ["both", "docx", "pdf"][exportMenu.indexOfSelectedItem]
            let exportJob = Process()
            exportJob.executableURL = companion
            exportJob.arguments = [work.appendingPathComponent("evidence.json").path, destination.path,
                                   "--manuscript", snapshot.path, "--format", outputType]
            exportJob.standardOutput = FileHandle.nullDevice
            exportJob.standardError = handle
            exportJob.terminationHandler = { [weak self] process in
                let code = process.terminationStatus
                DispatchQueue.main.async {
                    guard let self else { return }
                    self.finishExport(code, log: log, destination: destination)
                }
            }
            try exportJob.run()
            exportLog = handle
            busy = true
            export.isEnabled = false
            status.stringValue = "Preparing manuscript and evidence…"
        } catch { note(error.localizedDescription) }
    }

    private func finishExport(_ code: Int32, log: URL, destination: URL) {
        try? exportLog?.close()
        exportLog = nil
        busy = false
        export.isEnabled = true
        let message = (try? String(contentsOf: log, encoding: .utf8))?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        if code == 0 {
            let report = destination.appendingPathComponent("prose-verification.json")
            let count = (try? JSONDecoder().decode(ProseReport.self, from: Data(contentsOf: report)))?.warnings.count ?? 0
            let outcome = "Exported to \(destination.lastPathComponent)"
            status.stringValue = count == 0 ? outcome : "\(outcome) · \(count) prose warnings"
            if !message.isEmpty { note(message) }
        } else {
            status.stringValue = "Export did not finish."
            note(message.isEmpty ? "The exporter closed before saving the bundle." : message)
        }
    }

    private func confirmDiscard() -> Bool {
        guard changed else { return true }
        let dialog = NSAlert()
        dialog.messageText = "Discard unsaved layout changes?"
        dialog.informativeText = "Save the layout first to keep your edits."
        dialog.addButton(withTitle: "Keep editing")
        dialog.addButton(withTitle: "Discard changes")
        return dialog.runModal() == .alertSecondButtonReturn
    }

    @objc private func closeWindow() { window.performClose(nil) }

    func windowShouldClose(_ sender: NSWindow) -> Bool {
        if busy { note("The manuscript is exporting. Wait for it to finish before closing."); return false }
        return confirmDiscard()
    }

    func windowWillClose(_ notification: Notification) {
        try? FileManager.default.removeItem(at: work)
        NSApp.terminate(nil)
    }
}

extension NSBox {
    static func separator() -> NSBox {
        let box = NSBox()
        box.boxType = .separator
        return box
    }
}

@main
struct PalikoiPaperEditor {
    static func migratePanelPreferences() {
        guard Bundle.main.bundleIdentifier == "com.bnelabs.palikoi.manuscript" else { return }
        let defaults = UserDefaults.standard
        let marker = "PalikoiMigratedPanelPreferencesV1"
        guard !defaults.bool(forKey: marker) else { return }
        let legacy = defaults.persistentDomain(forName: "com.bnelabs.mantlume.manuscript") ?? [:]
        let current = defaults.persistentDomain(forName: "com.bnelabs.palikoi.manuscript") ?? [:]
        for name in [
            "NSOSPLastRootDirectory", "NSWindow Frame GoToSheet",
            "NSNavPanelExpandedSizeForOpenMode", "NSNavPanelExpandedSizeForSaveMode",
            "NSNavPanelExpandedStateForSaveMode", "NSNavLastUserSetHideExtensionButtonState"
        ] where current[name] == nil {
            if let value = legacy[name] {
                defaults.set(value, forKey: name)
            }
        }
        defaults.set(true, forKey: marker)
    }

    @MainActor static func main() {
        migratePanelPreferences()
        var temporary: URL?
        do {
            let arguments = CommandLine.arguments
            guard arguments.count == 2 else { throw EditorError("Use palikoi-paper-editor EVIDENCE.json.") }
            let executable = URL(fileURLWithPath: arguments[0]).standardizedFileURL
            let companion: URL
            if Bundle.main.bundleIdentifier == "com.bnelabs.palikoi.manuscript" {
                companion = Bundle.main.bundleURL.deletingLastPathComponent().deletingLastPathComponent()
                    .appendingPathComponent("MacOS/palikoi-paper")
            } else {
                companion = executable.deletingLastPathComponent().appendingPathComponent("palikoi-paper")
            }
            let files = FileManager.default
            let work = files.temporaryDirectory.appendingPathComponent("palikoi-manuscript-\(UUID().uuidString)")
            try files.createDirectory(at: work, withIntermediateDirectories: false,
                                      attributes: [.posixPermissions: 0o700])
            temporary = work
            let evidence = work.appendingPathComponent("evidence.json")
            if arguments[1] == "-" {
                var data = Data()
                while let chunk = try FileHandle.standardInput.read(upToCount: 65_536), !chunk.isEmpty {
                    guard data.count + chunk.count <= 80_000_000 else {
                        throw EditorError("Choose an evidence file of at most 80 MB.")
                    }
                    data.append(chunk)
                }
                try data.write(to: evidence, options: .atomic)
            } else {
                try files.copyItem(at: URL(fileURLWithPath: arguments[1]), to: evidence)
            }
            let template = Process()
            template.executableURL = companion
            template.arguments = ["template", evidence.path]
            let output = Pipe()
            let errors = work.appendingPathComponent("template.log")
            try Data().write(to: errors)
            template.standardOutput = output
            let log = try FileHandle(forWritingTo: errors)
            template.standardError = log
            try template.run()
            let catalog = output.fileHandleForReading.readDataToEndOfFile()
            template.waitUntilExit()
            try log.close()
            guard template.terminationStatus == 0 else {
                throw EditorError(try String(contentsOf: errors, encoding: .utf8))
            }
            let layout = try JSONDecoder().decode(Template.self, from: catalog)
            let app = NSApplication.shared
            app.setActivationPolicy(.regular)
            let editor = Editor(template: layout, companion: companion, work: work)
            editor.show()
            withExtendedLifetime(editor) { app.run() }
        } catch {
            if let temporary { try? FileManager.default.removeItem(at: temporary) }
            let message = "Palikoi manuscript editor: \(error.localizedDescription)\n"
            FileHandle.standardError.write(Data(message.utf8))
            exit(1)
        }
    }
}
