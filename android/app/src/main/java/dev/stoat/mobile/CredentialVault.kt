package dev.stoat.mobile

import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.AtomicFile
import java.io.File
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/** Encryption keys stay in Android Keystore. Only a versioned nonce and ciphertext reach disk. */
internal class CredentialVault(
    dir: File,
    private val alias: String = "dev.stoat.mobile.pairing.v1",
    filename: String = "desktop.credential",
) {
    companion object {
        fun account(dir: File) =
            CredentialVault(dir, "dev.stoat.mobile.account.v1", "account.credential")
    }

    private val file = AtomicFile(File(dir, filename))
    private val store by lazy { KeyStore.getInstance("AndroidKeyStore").apply { load(null) } }

    private fun existingKey() = store.getKey(alias, null) as? SecretKey

    private fun newKey(): SecretKey {
        val generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore")
        generator.init(
            KeyGenParameterSpec.Builder(
                    alias,
                    KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT,
                )
                .setKeySize(256)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .build()
        )
        return generator.generateKey()
    }

    fun readBytes(): ByteArray? {
        // AtomicFile may need to recover its backup even when the base is absent.
        val bytes = try {
            file.readFully()
        } catch (error: java.io.FileNotFoundException) {
            if (file.baseFile.exists() || File(file.baseFile.path + ".bak").exists()) throw error
            return null
        }
        require(bytes.size >= 29 && bytes.first() == 1.toByte())
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(
            Cipher.DECRYPT_MODE,
            checkNotNull(existingKey()),
            GCMParameterSpec(128, bytes, 1, 12),
        )
        return cipher.doFinal(bytes, 13, bytes.size - 13)
    }

    fun read(): String? {
        val plain = readBytes() ?: return null
        return try {
            String(plain, Charsets.UTF_8)
        } finally {
            plain.fill(0)
        }
    }

    fun save(value: String) {
        val plain = value.toByteArray(Charsets.UTF_8)
        try {
            saveBytes(plain)
        } finally {
            plain.fill(0)
        }
    }

    fun saveBytes(plain: ByteArray) {
        require(plain.isNotEmpty())
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.ENCRYPT_MODE, existingKey() ?: newKey())
        require(cipher.iv.size == 12)
        val ciphertext = cipher.doFinal(plain)
        val out = file.startWrite()
        try {
            out.write(1)
            out.write(cipher.iv)
            out.write(ciphertext)
            file.finishWrite(out)
        } catch (failure: Exception) {
            file.failWrite(out)
            throw failure
        }
        // Some Android versions only log a failed atomic rename. Do not
        // acknowledge the replacement until the new record is readable.
        val stored = checkNotNull(readBytes())
        try {
            check(stored.contentEquals(plain))
        } finally {
            stored.fill(0)
        }
    }

    fun forget() {
        file.delete()
        if (store.containsAlias(alias)) store.deleteEntry(alias)
        check(!file.baseFile.exists() && !File(file.baseFile.path + ".bak").exists())
    }
}
