//
//  ServerView.swift
//  Hollow
//
//  Server status, diagnostics and controls.
//

import SwiftUI

struct ServerView: View {
    @Bindable var model: AppModel
    @State private var confirmStopServer = false
    @State private var confirmRestartServer = false

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 18) {
                headline

                VStack(alignment: .leading, spacing: 12) {
                    SectionLabel(text: "Controls")
                    Card {
                        HStack(spacing: 9) {
                            Button {
                                Task { await model.startServer() }
                            } label: {
                                Label("Start", systemImage: "play.fill")
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.live, filled: true))
                            .disabled(model.serverState.isRunning)

                            Button {
                                if model.running.isEmpty {
                                    Task { await model.stopServer() }
                                } else {
                                    confirmStopServer = true
                                }
                            } label: {
                                Label("Stop server & browsers", systemImage: "stop.fill")
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.failed))
                            .disabled(!model.serverState.isRunning)
                            .confirmationDialog(
                                "Stop server while browsers are live?",
                                isPresented: $confirmStopServer,
                                titleVisibility: .visible
                            ) {
                                Button("Stop server & browsers", role: .destructive) {
                                    Task { await model.stopServer() }
                                }
                                Button("Cancel", role: .cancel) {}
                            } message: {
                                Text("\(model.running.count) browser\(model.running.count == 1 ? "" : "s") will be stopped first, then the API server.")
                            }

                            Button {
                                Task { await model.stopAllLiveBrowsers() }
                            } label: {
                                Label("Stop all browsers", systemImage: "stop.circle")
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.starting))
                            .disabled(model.running.isEmpty)
                            .help("Stop every live browser without stopping the API")
                            .accessibilityLabel("Stop all browsers")

                            Button {
                                if model.running.isEmpty {
                                    Task { await model.restartServer() }
                                } else {
                                    confirmRestartServer = true
                                }
                            } label: {
                                Label("Restart", systemImage: "arrow.clockwise.circle")
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.accent))
                            .disabled(model.serverState.isStarting)
                            .help("Stop then start the local API")
                            .accessibilityLabel("Restart server")
                            .confirmationDialog(
                                "Restart server while browsers are live?",
                                isPresented: $confirmRestartServer,
                                titleVisibility: .visible
                            ) {
                                Button("Restart (stop browsers first)", role: .destructive) {
                                    Task { await model.restartServer() }
                                }
                                Button("Cancel", role: .cancel) {}
                            } message: {
                                Text("\(model.running.count) browser\(model.running.count == 1 ? "" : "s") will be stopped, then the API will restart.")
                            }

                            Rectangle().fill(Palette.stroke).frame(width: 1, height: 20)

                            Button {
                                Task { await model.refresh() }
                            } label: {
                                Label("Refresh", systemImage: "arrow.clockwise")
                            }
                            .buttonStyle(SlabButtonStyle())
                            .disabled(!model.serverState.isRunning)

                            Spacer()
                        }
                    }
                }

                endpointsCard

                agentCard

                if case let .failed(reason) = model.serverState {
                    VStack(alignment: .leading, spacing: 12) {
                        SectionLabel(text: "Fault")
                        Card {
                            HStack(alignment: .top, spacing: 9) {
                                Image(systemName: "exclamationmark.triangle.fill")
                                    .foregroundStyle(Palette.failed)
                                Text(reason)
                                    .font(Typo.small)
                                    .foregroundStyle(Palette.text)
                                    .textSelection(.enabled)
                                    .fixedSize(horizontal: false, vertical: true)
                            }
                        }
                    }
                }

                VStack(alignment: .leading, spacing: 12) {
                    SectionLabel(text: "Data")
                    Card {
                        VStack(alignment: .leading, spacing: 10) {
                            HStack(alignment: .firstTextBaseline, spacing: 12) {
                                Text("ROOT")
                                    .font(Typo.monoSmall)
                                    .tracking(0.8)
                                    .foregroundStyle(Palette.textFaint)
                                    .frame(width: 64, alignment: .leading)
                                Text(model.server.dataRoot.path)
                                    .font(Typo.monoSmall)
                                    .foregroundStyle(Palette.textDim)
                                    .textSelection(.enabled)
                                    .lineLimit(1)
                                    .truncationMode(.head)
                            }
                            HStack(spacing: 9) {
                                Button {
                                    model.server.revealDataRoot()
                                } label: {
                                    Label("Reveal in Finder", systemImage: "folder")
                                }
                                .buttonStyle(SlabButtonStyle())

                                Button {
                                    model.server.openPanel()
                                } label: {
                                    Label("Open web panel", systemImage: "safari")
                                }
                                .buttonStyle(SlabButtonStyle())
                                .disabled(!model.serverState.isRunning)
                            }
                            .padding(.top, 2)
                        }
                    }
                }
            }
            .padding(18)
        }
    }

    // MARK: - Headline

    private var headline: some View {
        HStack(spacing: 12) {
            StatusDot(
                color: model.serverState.tint,
                size: 12,
                glow: model.serverState.isRunning
            )
            VStack(alignment: .leading, spacing: 3) {
                Text("Local server")
                    .font(.system(size: 19, weight: .semibold))
                    .foregroundStyle(Palette.text)
                Text(statusLine)
                    .font(Typo.mono)
                    .foregroundStyle(Palette.textDim)
                    .textSelection(.enabled)
            }
            Spacer()
        }
    }

    private var statusLine: String {
        switch model.serverState {
        case let .running(port):
            let agentLive = model.agentTasks.filter { $0.isLive }.count
            let agentPart = agentLive > 0 ? " · \(agentLive) agent task\(agentLive == 1 ? "" : "s")" : ""
            return "online · 127.0.0.1:\(port) · \(model.profiles.count) profiles · \(model.running.count) live\(agentPart)"
        case .starting:
            return "starting…"
        case .stopped:
            return "offline"
        case .failed:
            return "fault"
        }
    }

    // MARK: - Endpoints

    private var endpointsCard: some View {
        VStack(alignment: .leading, spacing: 12) {
            SectionLabel(text: "Endpoints")
            Card {
                VStack(alignment: .leading, spacing: 9) {
                    if case let .running(port) = model.serverState {
                        endpoint("API", "http://127.0.0.1:\(port)")
                        endpoint("PANEL", "http://127.0.0.1:\(port)/")
                        Text("Both answer on loopback only. API calls need `Authorization: Bearer <api.token>`; the panel carries its own token and takes it from the data root, so nothing goes in the URL.")
                            .font(Typo.small)
                            .foregroundStyle(Palette.textFaint)
                            .fixedSize(horizontal: false, vertical: true)
                            .padding(.top, 3)
                    } else {
                        Text("The server is not listening.")
                            .font(Typo.small)
                            .foregroundStyle(Palette.textFaint)
                    }
                }
            }
        }
    }

    private var agentCard: some View {
        VStack(alignment: .leading, spacing: 12) {
            SectionLabel(text: "Agent Diagnostics")
            Card {
                VStack(alignment: .leading, spacing: 9) {
                    if let cfg = model.agentConfig {
                        HStack(spacing: 6) {
                            StatusDot(color: cfg.hasApiKey ? Palette.live : Palette.textFaint, size: 6)
                            Text(cfg.hasApiKey ? "Authenticated" : "No API key")
                                .font(Typo.monoSmall)
                                .foregroundStyle(cfg.hasApiKey ? Palette.live : Palette.textFaint)
                        }
                        endpointValue("Model", cfg.model)
                        endpointValue("Endpoint", cfg.baseUrl)
                    } else {
                        Text("Agent configuration not loaded.")
                            .font(Typo.small)
                            .foregroundStyle(Palette.textFaint)
                    }
                    let agentLive = model.agentTasks.filter { $0.isLive }.count
                    if agentLive > 0 {
                        endpointValue("Active tasks", "\(agentLive)")
                    }
                }
            }
        }
    }

                private func endpoint(_ label: String, _ value: String) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 12) {
            Text(label)
                .font(Typo.monoSmall)
                .tracking(0.8)
                .foregroundStyle(Palette.textFaint)
                .frame(width: 64, alignment: .leading)
            Text(value)
                .font(Typo.mono)
                .foregroundStyle(Palette.accent)
                .textSelection(.enabled)
        }
    }

    private func endpointValue(_ label: String, _ value: String) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 12) {
            Text(label)
                .font(Typo.monoSmall)
                .tracking(0.8)
                .foregroundStyle(Palette.textFaint)
                .frame(width: 64, alignment: .leading)
            Text(value)
                .font(Typo.mono)
                .foregroundStyle(Palette.textDim)
                .textSelection(.enabled)
        }
    }
}
