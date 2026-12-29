// The actions of Plays in the Shortcuts app, in Spotlight and for Siri.
//
// Each one runs a command of Plays on the block in front.

import AppIntents
import Foundation
import UniformTypeIdentifiers

/// What Open opens.
enum Opened: String, AppEnum {
    case files, url

    static let typeDisplayRepresentation: TypeDisplayRepresentation = "What to Open"
    static let caseDisplayRepresentations: [Opened: DisplayRepresentation] = [
        .files: "File",
        .url: "URL",
    ]
}

struct Open: AppIntent {
    static let title: LocalizedStringResource = "Open File or URL"
    static let description = IntentDescription(
        "Opens files, folders or a stream in the window in front, and plays them.",
        searchKeywords: ["play", "video", "movie", "music", "stream", "link"])
    static let openAppWhenRun = true

    @Parameter(title: "What", default: .files) var what: Opened
    @Parameter(title: "Files", supportedTypeIdentifiers: ["public.item", "public.folder"])
    var files: [IntentFile]?
    @Parameter(title: "URL") var url: URL?
    @Parameter(title: "New Window", default: false) var newWindow: Bool

    static var parameterSummary: some ParameterSummary {
        Switch(\.$what) {
            Case(.url) {
                Summary("Open \(\.$what) \(\.$url)") { \.$newWindow }
            }
            DefaultCase {
                Summary("Open \(\.$what) \(\.$files)") { \.$newWindow }
            }
        }
    }

    func perform() async throws -> some IntentResult {
        let addresses: [String]
        switch what {
        case .files:
            guard let files, !files.isEmpty else { throw $files.needsValueError("Which files?") }
            addresses = try files.map { try place(of: $0) }
        case .url:
            guard let url else { throw $url.needsValueError("Which URL?") }
            addresses = [url.absoluteString]
        }
        try await Plays.run("app.open", with: ["urls": addresses, "new_window": newWindow])
        return .result()
    }

    /// The path of `file`. One that another action made has no path, so it is
    /// saved in the folder for temporary files.
    private func place(of file: IntentFile) throws -> String {
        if let url = file.fileURL {
            return url.path
        }
        let folder = FileManager.default.temporaryDirectory
            .appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let name = URL(fileURLWithPath: file.filename).lastPathComponent
        let saved = folder.appendingPathComponent(name)
        try file.data.write(to: saved)
        return saved.path
    }
}

struct Play: AppIntent {
    static let title: LocalizedStringResource = "Play"
    static let description = IntentDescription("Plays the file in front.", searchKeywords: ["resume"])

    func perform() async throws -> some IntentResult {
        try await Plays.run("block.playback.play")
        return .result()
    }
}

struct Pause: AppIntent {
    static let title: LocalizedStringResource = "Pause"
    static let description = IntentDescription("Pauses the file in front.", searchKeywords: ["stop"])

    func perform() async throws -> some IntentResult {
        try await Plays.run("block.playback.pause")
        return .result()
    }
}

struct GoToTime: AppIntent {
    static let title: LocalizedStringResource = "Go to Time"
    static let description = IntentDescription(
        "Plays the file in front from a time in it.", searchKeywords: ["seek", "position", "jump"])

    @Parameter(title: "Time", description: "The time from the start of the file.", defaultUnit: .seconds)
    var time: Measurement<UnitDuration>

    static var parameterSummary: some ParameterSummary {
        Summary("Go to \(\.$time)")
    }

    func perform() async throws -> some IntentResult {
        let seconds = time.converted(to: .seconds).value
        try await Plays.run("block.playback.seek", with: ["time": seconds])
        return .result()
    }
}

struct SetVolume: AppIntent {
    static let title: LocalizedStringResource = "Set Volume"
    static let description = IntentDescription(
        "Sets the volume of the file in front.", searchKeywords: ["loudness", "sound", "mute"])

    @Parameter(
        title: "Volume",
        description: "In percent. More than 100 makes the sound louder than in the file.")
    var volume: Int

    static var parameterSummary: some ParameterSummary {
        Summary("Set the volume to \(\.$volume)%")
    }

    func perform() async throws -> some IntentResult {
        try await Plays.run("block.audio.set_volume", with: ["volume": volume])
        return .result()
    }
}

struct TakeScreenshot: AppIntent {
    static let title: LocalizedStringResource = "Take Screenshot"
    static let description = IntentDescription(
        "Saves the picture that the file in front shows, in the folder and the format from the settings of Plays.",
        searchKeywords: ["picture", "image", "frame", "capture"])

    func perform() async throws -> some IntentResult & ReturnsValue<IntentFile> {
        struct Saved: Decodable { let path: String }
        let saved = try JSONDecoder().decode(
            Saved.self, from: await Plays.value(of: "block.video.take_screenshot"))
        return .result(value: IntentFile(fileURL: URL(fileURLWithPath: saved.path)))
    }
}

/// What the block in front plays.
struct WhatPlays: TransientAppEntity {
    static let typeDisplayRepresentation: TypeDisplayRepresentation = "What Plays Now"

    @Property(title: "Title") var title: String
    @Property(title: "File Path") var path: String?
    @Property(title: "URL") var url: URL?
    @Property(title: "Is Playing") var isPlaying: Bool
    @Property(title: "Position") var position: Measurement<UnitDuration>
    @Property(title: "Duration") var duration: Measurement<UnitDuration>?
    @Property(title: "Volume") var volume: Int
    @Property(title: "Speed") var speed: Double

    init() {
        title = ""
        isPlaying = false
        position = Measurement(value: 0, unit: .seconds)
        volume = 0
        speed = 1
    }

    var displayRepresentation: DisplayRepresentation {
        DisplayRepresentation(title: "\(title)")
    }
}

struct GetWhatPlays: AppIntent {
    static let title: LocalizedStringResource = "Get What Plays Now"
    static let description = IntentDescription(
        "Gets the title, the file, the position and the length of the file in front. If no file is open, it gets nothing.",
        searchKeywords: ["current", "track", "movie", "song", "position", "title"])

    /// The fields of `block.inspect` that the action has.
    private struct Block: Decodable {
        let title: String
        let file: String?
        let url: String?
        let playing: Bool
        let position: Double?
        let duration: Double?
        let volume: Double
        let speed: Double
    }

    func perform() async throws -> some IntentResult & ReturnsValue<WhatPlays?> & ProvidesDialog {
        let block: Block
        do {
            block = try JSONDecoder().decode(Block.self, from: await Plays.value(of: "block.inspect"))
        } catch let nothing as NothingOpen {
            return .result(value: nil, dialog: IntentDialog(nothing.localizedStringResource))
        }
        let plays = WhatPlays()
        plays.title = block.title
        plays.path = block.file
        plays.url = block.url.flatMap(URL.init(string:))
        plays.isPlaying = block.playing
        plays.position = Measurement(value: block.position ?? 0, unit: .seconds)
        plays.duration = block.duration.map { Measurement(value: $0, unit: .seconds) }
        plays.volume = Int(block.volume)
        plays.speed = block.speed
        return .result(value: plays, dialog: "\(block.title)")
    }
}

struct RunCommand: AppIntent {
    static let title: LocalizedStringResource = "Run Command"
    static let description = IntentDescription(
        "Runs any command of Plays, and gets what it returns as JSON.",
        searchKeywords: ["action", "script"])

    /// The commands, by their titles.
    struct Commands: DynamicOptionsProvider {
        func results() async throws -> ItemCollection<String> {
            let commands = try await Plays.commands()
            return ItemCollection {
                ItemSection(items: commands.map { command in
                    IntentItem(command.id, title: "\(command.title)", subtitle: "\(command.id)")
                })
            }
        }
    }

    @Parameter(
        title: "Command", description: "The id of the command, such as block.playback.seek.",
        optionsProvider: Commands())
    var command: String
    @Parameter(title: "Arguments", description: "A JSON object, such as {\"time\": 90}.")
    var arguments: String?

    static var parameterSummary: some ParameterSummary {
        Summary("Run \(\.$command) with \(\.$arguments)")
    }

    func perform() async throws -> some IntentResult & ReturnsValue<String> {
        var given: [String: Any] = [:]
        if let arguments, !arguments.allSatisfy(\.isWhitespace) {
            let json = try? JSONSerialization.jsonObject(with: Data(arguments.utf8))
            guard let object = json as? [String: Any] else {
                throw Failure(message: "The arguments must be a JSON object, such as {\"time\": 90}")
            }
            given = object
        }
        let value = try await Plays.value(of: command, with: given)
        return .result(value: String(decoding: value, as: UTF8.self))
    }
}

/// The actions that need no shortcut: Spotlight lists them, and Siri knows
/// their phrases.
struct Shortcuts: AppShortcutsProvider {
    static var appShortcuts: [AppShortcut] {
        AppShortcut(
            intent: Play(),
            phrases: ["Play in \(.applicationName)", "Resume \(.applicationName)"],
            shortTitle: "Play", systemImageName: "play.fill")
        AppShortcut(
            intent: Pause(),
            phrases: ["Pause \(.applicationName)", "Pause in \(.applicationName)"],
            shortTitle: "Pause", systemImageName: "pause.fill")
        AppShortcut(
            intent: GetWhatPlays(),
            phrases: ["What plays in \(.applicationName)", "What is playing in \(.applicationName)"],
            shortTitle: "What Plays Now", systemImageName: "info.circle")
        AppShortcut(
            intent: TakeScreenshot(),
            phrases: ["Take a screenshot in \(.applicationName)", "Take a \(.applicationName) screenshot"],
            shortTitle: "Take Screenshot", systemImageName: "camera")
        AppShortcut(
            intent: Open(),
            phrases: ["Open a file in \(.applicationName)"],
            shortTitle: "Open File", systemImageName: "folder")
        AppShortcut(
            intent: GoToTime(),
            phrases: ["Go to a time in \(.applicationName)"],
            shortTitle: "Go to Time", systemImageName: "clock")
        AppShortcut(
            intent: SetVolume(),
            phrases: ["Set the volume in \(.applicationName)", "Set the \(.applicationName) volume"],
            shortTitle: "Set Volume", systemImageName: "speaker.wave.2")
        AppShortcut(
            intent: RunCommand(),
            phrases: ["Run a command in \(.applicationName)"],
            shortTitle: "Run Command", systemImageName: "command")
    }
}
