// Touch ID for quick unlock. The private key is created inside the Secure
// Enclave and tied to the fingerprints enrolled at that moment, so the check is
// enforced by hardware rather than by this app. CryptoKit is Swift-only, hence
// this file; build.rs compiles it and touch_id.rs calls it.

import CryptoKit
import Foundation
import LocalAuthentication

private let ok: Int32 = 0
private let cancelled: Int32 = 1
private let failed: Int32 = 2
private let gone: Int32 = 3

private typealias EnclaveKey = SecureEnclave.P256.KeyAgreement.PrivateKey
/// Uncompressed P-256 public key.
private let publicKeyLength = 65

private func canUseBiometrics() -> Bool {
    LAContext().canEvaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, error: nil)
}

private func write(
    _ data: Data, _ out: UnsafeMutablePointer<UInt8>, _ capacity: Int,
    _ length: UnsafeMutablePointer<Int>
) -> Int32 {
    guard data.count <= capacity else { return failed }
    data.copyBytes(to: out, count: data.count)
    length.pointee = data.count
    return ok
}

private func symmetricKey(_ secret: SharedSecret, ephemeral: Data, recipient: Data) -> SymmetricKey
{
    secret.hkdfDerivedSymmetricKey(
        using: SHA256.self, salt: Data(),
        sharedInfo: Data("2fau quick unlock v1".utf8) + ephemeral + recipient,
        outputByteCount: 32)
}

@_cdecl("twofau_touch_id_available")
public func touchIdAvailable() -> Bool {
    SecureEnclave.isAvailable && canUseBiometrics()
}

@_cdecl("twofau_touch_id_create")
public func touchIdCreate(
    _ out: UnsafeMutablePointer<UInt8>, _ capacity: Int, _ length: UnsafeMutablePointer<Int>
) -> Int32 {
    guard
        let access = SecAccessControlCreateWithFlags(
            nil, kSecAttrAccessibleWhenUnlockedThisDeviceOnly,
            [.privateKeyUsage, .biometryCurrentSet], nil),
        let key = try? EnclaveKey(accessControl: access)
    else { return failed }
    return write(key.dataRepresentation, out, capacity, length)
}

@_cdecl("twofau_touch_id_wrap")
public func touchIdWrap(
    _ key: UnsafePointer<UInt8>, _ keyLength: Int,
    _ secret: UnsafePointer<UInt8>, _ secretLength: Int,
    _ out: UnsafeMutablePointer<UInt8>, _ capacity: Int, _ length: UnsafeMutablePointer<Int>
) -> Int32 {
    do {
        let recipient = try EnclaveKey(dataRepresentation: Data(bytes: key, count: keyLength))
            .publicKey
        let ephemeral = P256.KeyAgreement.PrivateKey()
        let ephemeralPublic = ephemeral.publicKey.x963Representation
        let shared = try ephemeral.sharedSecretFromKeyAgreement(with: recipient)
        let box = try AES.GCM.seal(
            Data(bytes: secret, count: secretLength),
            using: symmetricKey(
                shared, ephemeral: ephemeralPublic, recipient: recipient.x963Representation))
        guard let sealed = box.combined else { return failed }
        return write(ephemeralPublic + sealed, out, capacity, length)
    } catch {
        return failed
    }
}

@_cdecl("twofau_touch_id_unwrap")
public func touchIdUnwrap(
    _ key: UnsafePointer<UInt8>, _ keyLength: Int,
    _ wrapped: UnsafePointer<UInt8>, _ wrappedLength: Int,
    _ reason: UnsafePointer<UInt8>, _ reasonLength: Int,
    _ out: UnsafeMutablePointer<UInt8>, _ capacity: Int, _ length: UnsafeMutablePointer<Int>
) -> Int32 {
    // Without this a closed lid or a lockout would look like a dead key.
    guard canUseBiometrics() else { return failed }
    let data = Data(bytes: wrapped, count: wrappedLength)
    guard data.count > publicKeyLength else { return gone }
    let ephemeralPublic = Data(data.prefix(publicKeyLength))

    let context = LAContext()
    context.localizedReason = String(
        decoding: UnsafeBufferPointer(start: reason, count: reasonLength), as: UTF8.self)
    // The key accepts fingerprints only; the app's own field is the fallback.
    context.localizedFallbackTitle = ""
    do {
        let enclaveKey = try EnclaveKey(
            dataRepresentation: Data(bytes: key, count: keyLength), authenticationContext: context)
        let shared = try enclaveKey.sharedSecretFromKeyAgreement(
            with: P256.KeyAgreement.PublicKey(x963Representation: ephemeralPublic))
        let secret = try AES.GCM.open(
            AES.GCM.SealedBox(combined: data.dropFirst(publicKeyLength)),
            using: symmetricKey(
                shared, ephemeral: ephemeralPublic,
                recipient: enclaveKey.publicKey.x963Representation))
        return write(secret, out, capacity, length)
    } catch let error as LAError {
        switch error.code {
        case .userCancel, .appCancel, .systemCancel, .userFallback: return cancelled
        default: return failed
        }
    } catch {
        return gone
    }
}
