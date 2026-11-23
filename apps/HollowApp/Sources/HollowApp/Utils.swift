//
//  Utils.swift
//  Hollow
//
//  Shared utility functions and helpers used across the application.
//

import Foundation
import SwiftUI

// MARK: - Error handling utilities

extension HollowAPIError {
    /// User-friendly error message for display
    var userMessage: String {
        switch self {
        case let .server(status, message):
            if status == 401 { return "Authentication failed. Check your API token." }
            if status == 403 { return "Access denied. You don't have permission for this action." }
            if status == 404 { return "Resource not found. It may have been deleted." }
            if status == 409 { return "Conflict. The resource is in an incompatible state." }
            if status == 429 { return "Too many requests. Please wait and try again." }
            if status >= 500 { return "Server error. Please try again later." }
            return message
        case let .proxyCredential(_, message, _, _):
            // The sentence already names the proxy and the remedy; the fix is a
            // button elsewhere, not a rewording here.
            return message
        case let .transport(detail):
            if detail.contains("Could not reach") { return "Cannot connect to the server. Make sure it's running." }
            if detail.contains("timeout") { return "Request timed out. The server may be overloaded." }
            return detail
        }
    }
}

// MARK: - Validation utilities

extension String {
    /// Validates if a string is a valid hex color code
    var isValidHexColor: Bool {
        let hexRegex = try? NSRegularExpression(pattern: "^#([A-Fa-f0-9]{6}|[A-Fa-f0-9]{3})$", options: [])
        return hexRegex?.firstMatch(in: self, options: [], range: NSRange(location: 0, length: self.utf16.count)) != nil
    }
    
    /// Validates if a string is a valid hostname
    var isValidHostname: Bool {
        guard !isEmpty else { return false }
        let hostnameRegex = try? NSRegularExpression(pattern: "^([a-zA-Z0-9]([a-zA-Z0-9\\-]{0,61}[a-zA-Z0-9])?\\.)*[a-zA-Z0-9]([a-zA-Z0-9\\-]{0,61}[a-zA-Z0-9])?$", options: [])
        return hostnameRegex?.firstMatch(in: self, options: [], range: NSRange(location: 0, length: self.utf16.count)) != nil
    }
    
    /// Validates if a string is a valid IPv4 address
    var isValidIPv4: Bool {
        let parts = split(separator: ".")
        guard parts.count == 4 else { return false }
        return parts.allSatisfy { part in
            guard let value = Int(part) else { return false }
            return (0...255).contains(value)
        }
    }
}

// MARK: - File utilities

extension FileManager {
    /// Safely creates a directory if it doesn't exist
    func createDirectoryIfNeeded(at url: URL) throws {
        if !fileExists(atPath: url.path) {
            try createDirectory(at: url, withIntermediateDirectories: true)
        }
    }
    
    /// Gets the size of a directory in bytes
    func directorySize(at url: URL) throws -> UInt64 {
        let enumerator = enumerator(at: url, includingPropertiesForKeys: [.fileSizeKey])
        var totalSize: UInt64 = 0
        
        while let fileURL = enumerator?.nextObject() as? URL {
            let resourceValues = try fileURL.resourceValues(forKeys: [.fileSizeKey])
            if let fileSize = resourceValues.fileSize {
                totalSize += UInt64(fileSize)
            }
        }
        
        return totalSize
    }
}

// MARK: - View utilities

extension View {
    /// Applies a conditional modifier
    @ViewBuilder
    func `if`<Transform: View>(
        _ condition: Bool,
        transform: (Self) -> Transform
    ) -> some View {
        if condition {
            transform(self)
        } else {
            self
        }
    }
    
    /// Applies a conditional modifier with else branch
    @ViewBuilder
    func `if`<TrueContent: View, FalseContent: View>(
        _ condition: Bool,
        if ifTransform: (Self) -> TrueContent,
        else elseTransform: (Self) -> FalseContent
    ) -> some View {
        if condition {
            ifTransform(self)
        } else {
            elseTransform(self)
        }
    }
}

// MARK: - Binding utilities

extension Binding {
    /// Creates a binding that transforms values on the main actor.
    @MainActor
    func map<T>(
        transform: @escaping @Sendable (Value) -> T,
        reverseTransform: @escaping @Sendable (T) -> Value
    ) -> Binding<T> {
        Binding<T>(
            get: { transform(self.wrappedValue) },
            set: { self.wrappedValue = reverseTransform($0) }
        )
    }
}

// MARK: - Date utilities

extension Date {
    /// Formats a date as a relative time string (e.g., "2 hours ago")
    var relativeTime: String {
        let now = Date()
        let interval = now.timeIntervalSince(self)
        
        if interval < 60 { return "just now" }
        if interval < 3600 { return "\(Int(interval / 60))m ago" }
        if interval < 86400 { return "\(Int(interval / 3600))h ago" }
        if interval < 604800 { return "\(Int(interval / 86400))d ago" }
        
        let formatter = DateFormatter()
        formatter.dateStyle = .short
        return formatter.string(from: self)
    }
}

// MARK: - Task utilities

extension Task where Success == Never, Failure == Never {
    /// Runs an async operation with a bounded timeout.
    static func timeout(_ duration: Duration, operation: @escaping @Sendable () async throws -> Void) async {
        await withThrowingTaskGroup(of: Void.self) { group in
            group.addTask {
                try await operation()
            }
            group.addTask {
                try await Task.sleep(for: duration)
            }
            
            _ = try? await group.next()
            group.cancelAll()
        }
    }
}

// MARK: - String utilities for security

extension String {
    /// Sanitizes a string for safe display (removes potential XSS vectors)
    var sanitizedForDisplay: String {
        let dangerousCharacters = CharacterSet(charactersIn: "<>&\"'")
        return components(separatedBy: dangerousCharacters).joined(separator: "")
    }
    
    /// Masks sensitive information (like API keys) for logging
    func maskSensitiveInfo() -> String {
        guard count > 8 else { return "****" }
        let prefix = prefix(4)
        let suffix = suffix(4)
        return "\(prefix)****\(suffix)"
    }
}

// MARK: - Debug helpers

#if DEBUG
extension View {
    /// Adds a border for debugging layout
    func debugBorder(_ color: Color = .red, width: CGFloat = 1) -> some View {
        overlay(
            Rectangle()
                .stroke(color, lineWidth: width)
        )
    }
    
    /// Prints the view hierarchy for debugging
    func debugPrintHierarchy() -> some View {
        onAppear {
            print("View hierarchy for: \(type(of: self))")
        }
    }
}
#endif