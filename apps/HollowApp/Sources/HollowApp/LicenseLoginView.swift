//
//  LicenseLoginView.swift
//  Hollow
//
//  Full-window login & Access Key activation gate shown on first launch
//  (or after sign-out / revocation) before unlocking the Hollow workspace.
//

import SwiftUI
import AppKit

struct LicenseLoginView: View {
    @Bindable var model: AppModel
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.openURL) private var openURL

    @State private var emailInput: String = ""
    @State private var accessKeyInput: String = ""
    @State private var showKey: Bool = false
    @FocusState private var focusedField: Field?

    private enum Field {
        case email, key
    }

    private var canSubmit: Bool {
        !model.verifyingLicense
            && !emailInput.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            && !accessKeyInput.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    var body: some View {
        ZStack {
            Palette.void
                .ignoresSafeArea()
                .allowsHitTesting(false)

            if colorScheme == .dark {
                MatrixRainBackground()
                    .opacity(0.35)
                    .allowsHitTesting(false)
            }

            VStack(spacing: 0) {
                // Hidden-titlebar drag strip (keeps buttons interactive).
                HStack {
                    Spacer()
                }
                .frame(height: 36)
                .background(WindowDragHandle())

                Spacer(minLength: 16)

                VStack(alignment: .leading, spacing: 20) {
                    // Header brand block
                    HStack(spacing: 14) {
                        Image(systemName: "shield.lefthalf.filled")
                            .font(.system(size: 26, weight: .semibold))
                            .foregroundStyle(Palette.accent)
                            .frame(width: 48, height: 48)
                            .background(Palette.accent.opacity(0.14))
                            .overlay(
                                RoundedRectangle(cornerRadius: 12, style: .continuous)
                                    .strokeBorder(Palette.accent.opacity(0.35), lineWidth: 1)
                            )
                            .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
                            .accessibilityHidden(true)

                        VStack(alignment: .leading, spacing: 4) {
                            HStack(spacing: 8) {
                                Text("Hollow")
                                    .font(.system(.title2, weight: .semibold))
                                    .foregroundStyle(Palette.text)
                                PillBadge(text: "SIGN IN", tint: Palette.accent)
                            }
                            Text("Enter your billing email and the Access Key you received after purchase to unlock Hollow.")
                                .font(Typo.small)
                                .foregroundStyle(Palette.textDim)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                    }

                    Rectangle().fill(Palette.stroke).frame(height: 1)

                    // Form fields
                    VStack(alignment: .leading, spacing: 14) {
                        VStack(alignment: .leading, spacing: 6) {
                            Text("BILLING EMAIL")
                                .font(Typo.monoSmall)
                                .tracking(0.6)
                                .foregroundStyle(Palette.textFaint)
                            TextField("you@example.com", text: $emailInput)
                                .textFieldStyle(.plain)
                                .focused($focusedField, equals: .email)
                                .font(Typo.mono)
                                .foregroundStyle(Palette.text)
                                .padding(.horizontal, 11)
                                .padding(.vertical, 9)
                                .background(RoundedRectangle(cornerRadius: 8, style: .continuous).fill(Palette.inset))
                                .overlay(
                                    RoundedRectangle(cornerRadius: 8, style: .continuous)
                                        .strokeBorder(focusedField == .email ? Palette.accent : Palette.strokeStrong, lineWidth: 1)
                                )
                                .accessibilityLabel("Billing email")
                                .onSubmit { focusedField = .key }
                        }

                        VStack(alignment: .leading, spacing: 6) {
                            HStack {
                                Text("ACCESS KEY")
                                    .font(Typo.monoSmall)
                                    .tracking(0.6)
                                    .foregroundStyle(Palette.textFaint)
                                Spacer()
                                Text("Format: HLW-XXXX-XXXX-XXXX-XXXX")
                                    .font(Typo.monoSmall)
                                    .foregroundStyle(Palette.textFaint)
                            }

                            HStack(spacing: 8) {
                                if showKey {
                                    TextField("HLW-XXXX-XXXX-XXXX-XXXX", text: $accessKeyInput)
                                        .textFieldStyle(.plain)
                                        .focused($focusedField, equals: .key)
                                        .font(Typo.mono)
                                        .foregroundStyle(Palette.text)
                                        .onSubmit { submit() }
                                } else {
                                    SecureField("HLW-XXXX-XXXX-XXXX-XXXX", text: $accessKeyInput)
                                        .textFieldStyle(.plain)
                                        .focused($focusedField, equals: .key)
                                        .font(Typo.mono)
                                        .foregroundStyle(Palette.text)
                                        .onSubmit { submit() }
                                }

                                Button {
                                    showKey.toggle()
                                } label: {
                                    Image(systemName: showKey ? "eye.slash" : "eye")
                                        .font(.system(.subheadline))
                                        .foregroundStyle(Palette.textFaint)
                                }
                                .buttonStyle(.plain)
                                .accessibilityLabel(showKey ? "Hide Access Key" : "Show Access Key")
                                .help(showKey ? "Hide Access Key" : "Show Access Key")
                            }
                            .padding(.horizontal, 11)
                            .padding(.vertical, 9)
                            .background(RoundedRectangle(cornerRadius: 8, style: .continuous).fill(Palette.inset))
                            .overlay(
                                RoundedRectangle(cornerRadius: 8, style: .continuous)
                                    .strokeBorder(focusedField == .key ? Palette.accent : Palette.strokeStrong, lineWidth: 1)
                            )
                        }
                    }

                    if let error = model.licenseError, !error.isEmpty {
                        HStack(alignment: .top, spacing: 8) {
                            Image(systemName: "exclamationmark.triangle.fill")
                                .font(.system(.subheadline))
                                .foregroundStyle(Palette.failed)
                                .padding(.top, 1)
                            Text(error)
                                .font(Typo.small)
                                .foregroundStyle(Palette.failed)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                        .padding(.horizontal, 11)
                        .padding(.vertical, 9)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .background(Palette.failed.opacity(0.09))
                        .overlay(
                            RoundedRectangle(cornerRadius: 8, style: .continuous)
                                .strokeBorder(Palette.failed.opacity(0.35), lineWidth: 1)
                        )
                        .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
                    }

                    Button {
                        submit()
                    } label: {
                        HStack(spacing: 8) {
                            Spacer(minLength: 0)
                            if model.verifyingLicense {
                                ProgressView()
                                    .scaleEffect(0.6)
                                    .frame(width: 14, height: 14)
                                Text("Verifying Access Key…")
                            } else {
                                Image(systemName: "key.fill")
                                    .font(.system(.subheadline))
                                Text("Sign in & Activate Hollow")
                            }
                            Spacer(minLength: 0)
                        }
                        .padding(.vertical, 3)
                    }
                    .buttonStyle(SlabButtonStyle(tint: Palette.accent, filled: true))
                    .disabled(!canSubmit)
                    .keyboardShortcut(.return, modifiers: [])

                    Rectangle().fill(Palette.stroke).frame(height: 1)

                    // Purchase / retrieve key footer
                    VStack(alignment: .leading, spacing: 10) {
                        Text("DON’T HAVE AN ACCESS KEY YET?")
                            .font(Typo.monoSmall)
                            .tracking(0.6)
                            .foregroundStyle(Palette.textFaint)

                        Text("Subscribe on hollowbrowser.com (US$9.99 / month via Stripe). Your unique Access Key is issued immediately after payment confirmation.")
                            .font(Typo.small)
                            .foregroundStyle(Palette.textDim)
                            .fixedSize(horizontal: false, vertical: true)

                        HStack(spacing: 10) {
                            Button {
                                openURL(LicenseClient.subscribeURL)
                            } label: {
                                Label("Get Access Key — US$9.99 / mo", systemImage: "arrow.up.right")
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.accent))

                            Button {
                                openURL(LicenseClient.ordersURL)
                            } label: {
                                Label("Open Orders page", systemImage: "doc.text")
                            }
                            .buttonStyle(SlabButtonStyle(tint: Palette.textDim))
                        }

                        Text("Your Access Key is stored locally in macOS Keychain and verified over HTTPS against hollowbrowser.com.")
                            .font(Typo.small)
                            .foregroundStyle(Palette.textFaint)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
                .padding(24)
                .frame(maxWidth: 480)
                .background(Palette.panel)
                .overlay(
                    RoundedRectangle(cornerRadius: 14, style: .continuous)
                        .strokeBorder(Palette.strokeStrong, lineWidth: 1)
                )
                .clipShape(RoundedRectangle(cornerRadius: 14, style: .continuous))
                .shadow(color: .black.opacity(colorScheme == .dark ? 0.45 : 0.12), radius: 28, y: 12)
                .padding(.horizontal, 24)

                Spacer(minLength: 24)
            }
        }
        .onAppear {
            if let lastEmail = model.lastAttemptedLicenseEmail, !lastEmail.isEmpty, emailInput.isEmpty {
                emailInput = lastEmail
            }
            focusedField = emailInput.isEmpty ? .email : .key
        }
    }

    private func submit() {
        guard canSubmit else { return }
        let email = emailInput
        let key = accessKeyInput
        Task {
            let ok = await model.signInWithLicense(email: email, accessKey: key)
            if ok {
                accessKeyInput = ""
            }
        }
    }
}
