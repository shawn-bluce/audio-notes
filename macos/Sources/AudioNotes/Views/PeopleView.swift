import AudioNotesCore
import SwiftUI

/// The people in recordings: find and add them; those a speaker was named
/// after are there by themselves.
struct PeopleView: View {
    @Environment(AppModel.self) private var app

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            Text("给说话人起名字时可以从这里快速选。用过的名字会自动出现；名字相同就是同一个人。所有 Mac 共用。")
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
                ListChip(
                    text: person.name, note: person.recordings > 0 ? "\(person.recordings) 条录音" : nil,
                    isExact: person.name.lowercased() == app.personQuery.lowercased(),
                    remove: person.canRemove ? { app.removePerson(person.name) } : nil)
            }
        }
    }
}
