import WidgetKit
import SwiftUI

/// The app writes this into the shared App Group; the widget reads it.
/// Kept identical to the copy in Hollow/PhoneExtras.swift.
nonisolated struct WidgetSnapshot: Codable, Sendable {
    enum StatusKind: String, Codable, Sendable {
        case live, checking, failed, sample, idle
    }

    var statusKind: StatusKind
    var host: String
    var profileCount: Int
    var liveCount: Int
    var updatedAt: Date
    var taskLiveCount: Int? = nil
    var waitingCount: Int? = nil
}

nonisolated extension Color {
    init(hollowHex: String) {
        var value: UInt64 = 0
        let hex = hollowHex.trimmingCharacters(in: .alphanumerics.inverted)
        Scanner(string: hex).scanHexInt64(&value)
        let r, g, b: Double
        if hex.count == 6 {
            r = Double((value >> 16) & 0xFF) / 255
            g = Double((value >> 8) & 0xFF) / 255
            b = Double(value & 0xFF) / 255
        } else {
            r = 0.1; g = 0.1; b = 0.12
        }
        self.init(red: r, green: g, blue: b)
    }
}

nonisolated struct Provider: TimelineProvider {
    func placeholder(in context: Context) -> Entry {
        Entry(date: .now, snapshot: WidgetSnapshot(statusKind: .live, host: "hollow.local", profileCount: 4, liveCount: 2, updatedAt: .now))
    }

    func getSnapshot(in context: Context, completion: @escaping @Sendable (Entry) -> Void) {
        completion(Entry(date: .now, snapshot: Self.load()))
    }

    func getTimeline(in context: Context, completion: @escaping @Sendable (Timeline<Entry>) -> Void) {
        let entry = Entry(date: .now, snapshot: Self.load())
        let refresh = Calendar.current.date(byAdding: .second, value: 900, to: .now) ?? .now.addingTimeInterval(900)
        completion(Timeline(entries: [entry], policy: .after(refresh)))
    }

    private static func load() -> WidgetSnapshot? {
        guard let data = UserDefaults(suiteName: "group.com.hollowbrowser.ios")?.data(forKey: "hollow.widget.snapshot") else { return nil }
        return try? JSONDecoder().decode(WidgetSnapshot.self, from: data)
    }
}

nonisolated struct Entry: TimelineEntry {
    let date: Date
    let snapshot: WidgetSnapshot?
}

nonisolated private extension WidgetSnapshot {
    var statusLabel: String {
        switch statusKind {
        case .live: "Connected"
        case .checking: "Checking…"
        case .failed: "Can't reach"
        case .sample: "Sample"
        case .idle: "Not connected"
        }
    }

    var statusColor: Color {
        switch statusKind {
        case .live: Color(hollowHex: "#33DD9D")
        case .checking: Color(hollowHex: "#FDC437")
        case .failed: Color(hollowHex: "#FC6F6F")
        case .sample, .idle: Color(hollowHex: "#8B92A3")
        }
    }

    var systemImage: String {
        switch statusKind {
        case .live: "checkmark.circle.fill"
        case .checking: "circle.dotted"
        case .failed: "xmark.circle.fill"
        case .sample: "flask.fill"
        case .idle: "pause.circle.fill"
        }
    }
}

nonisolated struct WidgetView: View {
    var entry: Provider.Entry

    var body: some View {
        Group {
            if let snapshot = entry.snapshot {
                content(snapshot)
            } else {
                VStack(alignment: .leading, spacing: 6) {
                    Image(systemName: "server.rack")
                        .font(.title3)
                        .foregroundStyle(Color(hollowHex: "#7496FF"))
                    Text("Hollow").font(.headline).foregroundStyle(.white)
                    Text("Open the app once to see your server here.")
                        .font(.caption2)
                        .foregroundStyle(.secondary)
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            }
        }
        .containerBackground(Color(hollowHex: "#12151C"), for: .widget)
    }

    private func content(_ snapshot: WidgetSnapshot) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 5) {
                Image(systemName: snapshot.systemImage)
                    .font(.caption.weight(.bold))
                    .foregroundStyle(snapshot.statusColor)
                Text("HOLLOW")
                    .font(.system(size: 10, weight: .heavy))
                    .tracking(1.2)
                    .foregroundStyle(.secondary)
            }
            Text(snapshot.statusLabel)
                .font(.system(.headline, design: .rounded).weight(.bold))
                .foregroundStyle(snapshot.statusColor)
                .lineLimit(1)
                .minimumScaleFactor(0.7)
            Spacer(minLength: 0)
            VStack(alignment: .leading, spacing: 3) {
                Text(snapshot.host)
                    .font(.system(size: 11, weight: .medium))
                    .foregroundStyle(.white)
                    .lineLimit(1)
                    .truncationMode(.middle)
                HStack(spacing: 4) {
                    Circle()
                        .fill(Color(hollowHex: "#33DD9D"))
                        .frame(width: 5, height: 5)
                    Text("\(snapshot.liveCount) live · \(snapshot.profileCount) profiles")
                        .font(.system(size: 10))
                        .foregroundStyle(.secondary)
                }
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
    }
}

struct StatusWidget: Widget {
    let kind: String = "StatusWidget"

    var body: some WidgetConfiguration {
        StaticConfiguration(kind: kind, provider: Provider()) { entry in
            WidgetView(entry: entry)
        }
        .configurationDisplayName("Hollow status")
        .description("Your Hollow server's connection and how many profiles are live.")
        .supportedFamilies([.systemSmall, .systemMedium])
    }
}
