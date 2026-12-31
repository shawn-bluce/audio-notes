import AudioNotesCore
import SwiftUI

/// The people in recordings: find and add them; those a speaker was named
/// after are there by themselves.
struct PeopleView: View {
    @Environment(AppModel.self) private var app

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            Text("给说话人起名字时可以从这里快速选。用过的名字会自动出现；名字相同就是同一个人；同一个人有两个名字时，点其中一个来合并。所有 Mac 共用。")
                .foregroundStyle(Theme.sub)
            People(people: app.people)
        }
        .disabled(app.libraryState != .ready)
    }
}

private struct People: View {
    @Environment(AppModel.self) private var app
    /// Not shown directly: a change makes the view look them up again.
    let people: [PersonInfo]

    var body: some View {
        @Bindable var app = app
        let lookup = app.core.peopleLookup(query: app.personQuery)
        AddField("查找，或输入名字按回车添加", text: $app.personQuery, canAdd: lookup.canAdd) {
            app.addPeople(app.personQuery)
        }
        Text(lookup.info).font(.system(size: 13)).foregroundStyle(Theme.sub).frame(height: 32)
        FlowLayout(spacing: 8) {
            ForEach(lookup.matches, id: \.name) { person in
                PersonChip(person: person)
            }
        }
    }
}

/// A click, left or right, opens what can be done with the person.
private struct PersonChip: View {
    @Environment(AppModel.self) private var app
    let person: PersonInfo

    var body: some View {
        ListChip(
            text: person.name, note: person.recordings > 0 ? "\(person.recordings) 条录音" : nil,
            isExact: person.name.lowercased() == app.personQuery.lowercased(), remove: remove
        )
        .contentShape(.capsule)
        .onTapGesture { app.mergingPerson = person.name }
        .onRightClick { app.mergingPerson = person.name }
        .help("合并到另一个人")
        .accessibilityAction(named: "合并") { app.mergingPerson = person.name }
        .popover(isPresented: isOpen, arrowEdge: .bottom) { MergeEditor(person: person, remove: remove) }
    }

    private var remove: (() -> Void)? {
        person.canRemove ? { app.removePerson(person.name) } : nil
    }

    private var isOpen: Binding<Bool> {
        Binding(
            get: { app.mergingPerson == person.name },
            set: { if !$0, app.mergingPerson == person.name { app.mergingPerson = nil } })
    }
}

/// Finds whom to merge the person into.
private struct MergeEditor: View {
    @Environment(AppModel.self) private var app
    let person: PersonInfo
    let remove: (() -> Void)?
    @State private var query = ""
    /// The one that Return takes.
    @State private var choice = 0
    @FocusState private var isFocused: Bool

    var body: some View {
        let targets = app.core.mergeTargets(name: person.name, query: query)
        VStack(alignment: .leading, spacing: 6) {
            Text("把“\(person.name)”合并到").foregroundStyle(Theme.sub).lineLimit(1).padding(.horizontal, 10)
            PlainField("查找参会人", text: $query)
                .focused($isFocused)
                .onAppear { isFocused = true }
                .onChange(of: query) { choice = 0 }
                .onSubmit { if targets.indices.contains(choice) { merge(into: targets[choice]) } }
                .onKeyPress(.downArrow) { move(1, in: targets) }
                .onKeyPress(.upArrow) { move(-1, in: targets) }
                .onExitCommand { app.mergingPerson = nil }
                .padding(.horizontal, 10)
                .frame(height: 34)
                .rounded(Theme.lift, 10)
            if targets.isEmpty {
                Text("没有找到其他人").foregroundStyle(Theme.sub).padding(.horizontal, 10).frame(height: 30)
            }
            VStack(spacing: 0) {
                ForEach(Array(targets.enumerated()), id: \.element.name) { i, target in
                    Button {
                        merge(into: target)
                    } label: {
                        HStack(spacing: 8) {
                            Text(target.name).lineLimit(1)
                            Spacer(minLength: 0)
                            if target.recordings > 0 {
                                Text("\(target.recordings) 条录音").font(.system(size: 12)).foregroundStyle(Theme.sub)
                            }
                        }
                        .padding(.horizontal, 10)
                        .frame(minHeight: 30)
                    }
                    .buttonStyle(QuietButton(isOn: i == choice, radius: 10))
                }
            }
            if let remove {
                Button {
                    app.mergingPerson = nil
                    remove()
                } label: {
                    Text("删除“\(person.name)”")
                        .lineLimit(1)
                        .padding(.horizontal, 10)
                        .frame(maxWidth: .infinity, minHeight: 32, alignment: .leading)
                }
                .buttonStyle(QuietButton(radius: 10))
                .padding(.top, 6)
            }
        }
        .font(.system(size: 13))
        .padding(10)
        .frame(width: 240)
        .popoverStyle()
    }

    private func move(_ step: Int, in targets: [PersonInfo]) -> KeyPress.Result {
        // An input method uses the arrows for its own candidates.
        if (NSApp.keyWindow?.firstResponder as? NSTextView)?.hasMarkedText() == true { return .ignored }
        choice = max(0, min(choice + step, targets.count - 1))
        return .handled
    }

    private func merge(into target: PersonInfo) {
        app.mergingPerson = nil
        app.askMergePeople(person, into: target.name)
    }
}
