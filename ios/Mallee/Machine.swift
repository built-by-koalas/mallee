import CryptoKit
import Foundation
import NIOSSH
import Security

struct Machine: Codable, Equatable {
    var host = ""
    var user = ""
    var port = 22
    var project = ""
    var fingerprint: String?

    var valid: Bool {
        !host.isEmpty && !user.isEmpty && (1...65535).contains(port)
            && !host.contains(where: \.isWhitespace) && !user.contains(where: \.isWhitespace)
            && ![host, user, project].contains { $0.contains(where: { $0.isNewline || $0 == "\0" }) }
    }

    func command(new: Bool, effort: Effort) -> String {
        let home = project.hasPrefix("~/") || project == "~"
        let path = home ? String(project.dropFirst()) : (project.isEmpty ? "." : project)
        let quoted = "'" + path.replacingOccurrences(of: "'", with: "'\\''") + "'"
        let directory = home ? #""$HOME$1""# : #""$1""#
        let script = #"export PATH="$HOME/.local/bin:$HOME/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"; "# +
            "cd -- \(directory) || exit 1; exec mallee connect --koala --agent claude --model opus --effort \(effort.rawValue)" +
            (new ? " --new" : "")
        return "exec sh -c '\(script)' mallee \(quoted)"
    }

    func verify(_ key: NIOSSHPublicKey) throws {
        let fields = String(openSSHPublicKey: key).split(separator: " ")
        guard fields.count == 2, let blob = Data(base64Encoded: String(fields[1])) else { throw ConnectionError.hostChanged }
        let digest = Data(SHA256.hash(data: blob)).base64EncodedString().trimmingCharacters(in: CharacterSet(charactersIn: "="))
        let actual = "SHA256:" + digest
        guard let fingerprint else { throw ConnectionError.verify(actual) }
        guard actual == fingerprint else { throw ConnectionError.hostChanged }
    }
}

enum Effort: String, CaseIterable, Codable {
    case low, medium, high, xhigh, max
}

enum ConnectionError: LocalizedError, Equatable {
    case verify(String), hostChanged, keychain(OSStatus), unauthorized, incompatible, tooLong, closed, remote(String)

    var errorDescription: String? {
        switch self {
        case .verify: "Verify the SSH host key."
        case .hostChanged: "SSH host key changed. Check the machine before forgetting the saved connection."
        case .keychain(let status): "Can’t access the SSH key (\(status))."
        case .unauthorized: "SSH refused this key. Copy the public key from the menu and add it to ~/.ssh/authorized_keys on the machine."
        case .incompatible: "Update Mallee on the machine to a version with connect --koala."
        case .tooLong: "Mallee sent a line too large to read."
        case .closed: "Connection closed. Check the machine and reconnect."
        case .remote(let message): message
        }
    }
}

enum Identity {
    static func key() throws -> NIOSSHPrivateKey {
        let query: [CFString: Any] = [
            kSecClass: kSecClassGenericPassword, kSecAttrService: "dev.mllee.Mallee.ssh",
            kSecAttrAccount: "ed25519"
        ]
        var item: CFTypeRef?
        let status = SecItemCopyMatching(query.merging([kSecReturnData: true]) { _, v in v } as CFDictionary, &item)
        if status == errSecSuccess, let data = item as? Data {
            return try NIOSSHPrivateKey(ed25519Key: Curve25519.Signing.PrivateKey(rawRepresentation: data))
        }
        guard status == errSecItemNotFound else { throw ConnectionError.keychain(status) }
        let key = Curve25519.Signing.PrivateKey()
        let attributes = query.merging([kSecValueData: key.rawRepresentation,
                                        kSecAttrAccessible: kSecAttrAccessibleWhenUnlockedThisDeviceOnly]) { _, v in v }
        let saved = SecItemAdd(attributes as CFDictionary, nil)
        guard saved == errSecSuccess else { throw ConnectionError.keychain(saved) }
        return NIOSSHPrivateKey(ed25519Key: key)
    }

    static func publicKey() throws -> String {
        try String(openSSHPublicKey: key().publicKey) + " mallee-iphone"
    }
}
