#!/usr/bin/env swift
// hollow-pair-qr.command — generate a Hollow pairing QR code on your Mac.
//
// Double-click this file (or run `swift hollow-pair-qr.command` in Terminal).
// It asks for your server address, the API token and any proxy lines, shows a
// QR code, and you scan it with Hollow on iPhone (Library → Scan QR code, or
// a profile's connection chooser). No dependencies: everything is system
// Swift with CoreImage.
//
// The pairing link looks like:
//   hollow://pair?v=1&server=<url>&token=<token>&proxy=<host:port[:user:pass]>
//
// Hollow Desktop's own iOS Companion Pairing sheet also makes a pairing QR
// (hollow://pair?v=1&url=<https tunnel>&token=hlw_tok_…&host=<Mac name>); the
// iPhone app reads both. Use this script when you also want to pass proxies.

import AppKit
import CoreImage

func ask(_ question: String, _ placeholder: String, isSecure: Bool = false) -> String {
    let alert = NSAlert()
    alert.messageText = question
    alert.informativeText = "Leave empty and press Skip if this doesn't apply."
    let input = NSSecureTextField(frame: NSRect(x: 0, y: 0, width: 340, height: 24))
    input.placeholderString = placeholder
    if !isSecure { input.isSecureTextEntry = false }
    alert.accessoryView = input
    alert.addButton(withTitle: "OK")
    alert.addButton(withTitle: "Skip")
    alert.window.initialFirstResponder = input
    return alert.runModal() == .alertFirstButtonReturn
        ? input.stringValue.trimmingCharacters(in: .whitespacesAndNewlines) : ""
}

func pickTokenFile() -> String {
    let panel = NSOpenPanel()
    panel.canChooseFiles = true
    panel.canChooseDirectories = false
    panel.allowsMultipleSelection = false
    panel.message = "Choose the api.token file in Hollow's data folder (or skip and paste the token)."
    guard panel.runModal() == .OK, let url = panel.url,
          let contents = try? String(contentsOf: url, encoding: .utf8) else { return "" }
    return contents.trimmingCharacters(in: .whitespacesAndNewlines)
}

print("Hollow pairing code generator")

let server = ask("Server address as Hollow on iPhone should reach it", "https://your-tunnel.trycloudflare.com or http://192.168.1.20:8787")
var token = ""
let alert = NSAlert()
alert.messageText = "API token"
alert.informativeText = "Choose a token file, or paste the token's contents."
let tokenField = NSSecureTextField(frame: NSRect(x: 0, y: 0, width: 340, height: 24))
tokenField.placeholderString = "Paste token contents (optional)"
tokenField.isSecureTextEntry = false
alert.accessoryView = tokenField
alert.addButton(withTitle: "Choose file…")
alert.addButton(withTitle: "Use pasted text")
alert.addButton(withTitle: "Skip")
let choice = alert.runModal()
if choice == .alertFirstButtonReturn {
    token = pickTokenFile()
} else if choice == NSApplication.ModalResponse.alertSecondButtonReturn {
    token = tokenField.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
}

var proxies: [String] = []
while proxies.count < 5 {
    let line = ask("Proxy line \(proxies.count + 1) to pair (optional)", "host:port:user:pass or socks5://user:pass@host:port")
    guard !line.isEmpty else { break }
    proxies.append(line)
}

var items: [URLQueryItem] = [URLQueryItem(name: "v", value: "1")]
if !server.isEmpty { items.append(URLQueryItem(name: "server", value: server)) }
if !token.isEmpty { items.append(URLQueryItem(name: "token", value: token)) }
for proxy in proxies { items.append(URLQueryItem(name: "proxy", value: proxy)) }
guard server.isEmpty == false || proxies.isEmpty == false else {
    print("Nothing to pair: enter a server address or at least one proxy.")
    exit(1)
}
var components = URLComponents()
components.scheme = "hollow"
components.host = "pair"
components.queryItems = items
guard let link = components.url?.absoluteString else {
    print("Couldn't build the pairing link.")
    exit(1)
}

let filter = CIFilter(name: "CIQRCodeGenerator")!
filter.setValue(Data(link.utf8), forKey: "inputMessage")
filter.setValue("M", forKey: "inputCorrectionLevel")
guard let output = filter.outputImage else {
    print("QR generation failed.")
    exit(1)
}
let scaled = output.transformed(by: CGAffineTransform(scaleX: 10, y: 10))
let rep = NSCIImageRep(ciImage: scaled)
let image = NSImage(size: rep.size)
image.addRepresentation(rep)

let app = NSApplication.shared
app.setActivationPolicy(.regular)

let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 380, height: 520),
                      styleMask: [.titled, .closable], backing: .buffered, defer: false)
window.title = "Hollow pairing code"
window.center()

let stack = NSStackView()
stack.orientation = .vertical
stack.alignment = .centerX
stack.spacing = 16
stack.edgeInsets = NSEdgeInsets(top: 24, left: 24, bottom: 24, right: 24)

let imageView = NSImageView(image: image)
imageView.imageScaling = .scaleProportionallyUpOrDown
imageView.widthAnchor.constraint(equalToConstant: 300).isActive = true
imageView.heightAnchor.constraint(equalToConstant: 300).isActive = true
stack.addArrangedSubview(imageView)

let linkField = NSTextField(string: link)
linkField.isEditable = false
linkField.isSelectable = true
linkField.font = NSFont.monospacedSystemFont(ofSize: 10, weight: .regular)
linkField.isBezeled = true
linkField.bezelStyle = .roundedBezel
linkField.translatesAutoresizingMaskIntoConstraints = false
stack.addArrangedSubview(linkField)
linkField.widthAnchor.constraint(equalToConstant: 320).isActive = true

let hint = NSTextField(wrappingLabelWithString: "Open Hollow on iPhone → Library → Scan QR code (or a profile's connection chooser) and point the camera at this code.")
hint.font = NSFont.systemFont(ofSize: 11)
hint.textColor = .secondaryLabelColor
hint.preferredMaxLayoutWidth = 320
stack.addArrangedSubview(hint)

window.contentView = stack
window.makeKeyAndOrderFront(nil)
app.activate(ignoringOtherApps: true)
app.run()
