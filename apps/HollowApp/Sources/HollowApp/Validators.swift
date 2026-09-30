//
//  Validators.swift
//  Hollow
//
//  Input validation utilities for forms and user data.
//

import Foundation

// MARK: - Validation result

enum ValidationResult {
    case valid
    case invalid(reason: String)
    
    var isValid: Bool {
        if case .valid = self { return true }
        return false
    }
    
    var errorMessage: String? {
        if case let .invalid(reason) = self { return reason }
        return nil
    }
}

// MARK: - Proxy validation

struct ProxyValidator {
    static func validate(host: String, port: String, username: String, password: String) -> ValidationResult {
        if host.trimmingCharacters(in: .whitespaces).isEmpty {
            return .invalid(reason: "Host cannot be empty")
        }
        
        if !host.isValidHostname && !host.isValidIPv4 {
            return .invalid(reason: "Invalid hostname or IP address")
        }
        
        guard let portNum = Int(port.trimmingCharacters(in: .whitespaces)) else {
            return .invalid(reason: "Port must be a number")
        }
        
        guard (1...65535).contains(portNum) else {
            return .invalid(reason: "Port must be between 1 and 65535")
        }
        
        let trimmedUser = username.trimmingCharacters(in: .whitespaces)
        let trimmedPass = password.trimmingCharacters(in: .whitespaces)
        
        // Both or neither must be set
        if (trimmedUser.isEmpty != trimmedPass.isEmpty) {
            return .invalid(reason: "Username and password must be set together")
        }
        
        return .valid
    }
}

// MARK: - Profile validation

struct ProfileValidator {
    static func validateName(_ name: String) -> ValidationResult {
        let trimmed = name.trimmingCharacters(in: .whitespacesAndNewlines)
        
        if trimmed.isEmpty {
            return .invalid(reason: "Profile name cannot be empty")
        }
        
        if trimmed.count > 100 {
            return .invalid(reason: "Profile name must be less than 100 characters")
        }
        
        // Check for invalid characters
        let invalidChars = CharacterSet(charactersIn: "/\\:*?\"<>|")
        if trimmed.rangeOfCharacter(from: invalidChars) != nil {
            return .invalid(reason: "Profile name contains invalid characters")
        }
        
        return .valid
    }
    
    static func validateColor(_ color: String) -> ValidationResult {
        let trimmed = color.trimmingCharacters(in: .whitespacesAndNewlines)
        
        if trimmed.isEmpty {
            return .valid // Empty means default
        }
        
        if !trimmed.isValidHexColor {
            return .invalid(reason: "Invalid hex color format (use #RGB or #RRGGBB)")
        }
        
        return .valid
    }
    
    static func validateGeometry(_ geometry: WindowGeometry) -> ValidationResult {
        if let maxWidth = geometry.maxWidth, maxWidth < 100 {
            return .invalid(reason: "Max width must be at least 100")
        }
        
        if let maxHeight = geometry.maxHeight, maxHeight < 100 {
            return .invalid(reason: "Max height must be at least 100")
        }
        
        if let minWidth = geometry.minWidth, minWidth < 100 {
            return .invalid(reason: "Min width must be at least 100")
        }
        
        if let minHeight = geometry.minHeight, minHeight < 100 {
            return .invalid(reason: "Min height must be at least 100")
        }
        
        // Validate that min <= max if both are set
        if let minWidth = geometry.minWidth, let maxWidth = geometry.maxWidth, minWidth > maxWidth {
            return .invalid(reason: "Min width cannot exceed max width")
        }
        
        if let minHeight = geometry.minHeight, let maxHeight = geometry.maxHeight, minHeight > maxHeight {
            return .invalid(reason: "Min height cannot exceed max height")
        }
        
        return .valid
    }
}

// MARK: - URL validation

struct URLValidator {
    static func validateHTTPURL(_ string: String) -> ValidationResult {
        let trimmed = string.trimmingCharacters(in: .whitespacesAndNewlines)
        
        if trimmed.isEmpty {
            return .invalid(reason: "URL cannot be empty")
        }
        
        guard let url = URL(string: trimmed) else {
            return .invalid(reason: "Invalid URL format")
        }
        
        guard url.scheme == "http" || url.scheme == "https" else {
            return .invalid(reason: "URL must use http:// or https://")
        }
        
        return .valid
    }
}

// MARK: - API key validation

struct APIKeyValidator {
    static func validateBrowserUseKey(_ key: String) -> ValidationResult {
        let trimmed = key.trimmingCharacters(in: .whitespacesAndNewlines)
        
        if trimmed.isEmpty {
            return .invalid(reason: "API key cannot be empty")
        }
        
        if trimmed.count < 8 {
            return .invalid(reason: "API key appears too short")
        }
        
        return .valid
    }
}