import WidgetKit
import SwiftUI

@main
struct StatusWidgetBundle: WidgetBundle {
    var body: some Widget {
        StatusWidget()
        AgentsLockWidget()
        AgentLiveActivity()
        PauseAgentsControl()
    }
}
