package org.licash.wallet

import java.time.LocalDate
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.licash.core.HubBackupStatus
import org.licash.core.HubRestore
import org.licash.core.Network
import org.licash.wallet.ui.autoBackupState
import org.licash.wallet.ui.autoBackupSummary
import org.licash.wallet.ui.hubBackupLine
import org.licash.wallet.ui.hubRestoreContracts
import org.licash.wallet.ui.hubRestoreHolds
import org.licash.wallet.ui.hubRestoreSummary

class BackupTest {
    @Test fun aWrittenListOfWordsReadsAsTheWordsAlone() {
        assertEquals(listOf("abandon", "ability", "zoo"), phraseWords(" 1. Abandon,\n2) ability\t 24. ZOO "))
        assertEquals(emptyList<String>(), phraseWords("  1. 2. "))
    }

    @Test fun theCopiedWordsCarryTheBirthdayOnALineAfterThem() {
        assertEquals("abandon ability zoo\nbirthday 800000", phraseCopy(listOf("abandon", "ability", "zoo"), 800_000u))
        assertEquals("abandon ability zoo", phraseCopy(listOf("abandon", "ability", "zoo"), null))
    }

    @Test fun theCopiedLineReadsBackAsWordsAndABirthday() {
        val words = listOf("abandon", "ability", "zoo")
        assertEquals(PastedPhrase(words, 800_000u), parsePhrase(phraseCopy(words, 800_000u)))
        assertEquals(PastedPhrase(words, null), parsePhrase(phraseCopy(words, null)))
        // Numbered, wrapped, any case, the line moved or spelled out: the same.
        assertEquals(PastedPhrase(words, 7u), parsePhrase(" 1. Abandon,\n2) ability\t 24. ZOO \n\n Birthday:  block 7 "))
        assertEquals(PastedPhrase(words, 800_000u), parsePhrase("birthday 800,000\nabandon ability zoo"))
    }

    @Test fun aBirthdayLineIsNeverAWordOfThePhrase() {
        val none = parsePhrase("abandon birthday")
        assertEquals(PastedPhrase(listOf("abandon"), null), none)
        assertEquals(PastedPhrase(listOf("abandon"), null), parsePhrase("abandon birthday 99999999999"))
    }

    @Test fun aBackupFileTellsItsNetworkApartFromBitcoins() {
        val day = LocalDate.of(2026, 11, 16)
        assertEquals("licash-backup-2026-11-16.licash", backupName(Network.BITCOIN, day))
        assertEquals("licash-signet-backup-2026-11-16.licash", backupName(Network.SIGNET, day))
    }

    @Test fun automaticBackupsTellWhetherOnAndWhatFails() {
        assertEquals("Off: everything, to a folder you sync", autoBackupState(null))
        assertEquals("On, none written yet", autoBackupState(AutoBackup(at = null)))
        assertEquals("Failing: the folder is gone.", autoBackupState(AutoBackup(at = 1L, problem = "the folder is gone.")))
        assertTrue(autoBackupState(AutoBackup(at = 1_800_000_000_000L)).startsWith("On, last "))
    }

    @Test fun theSystemBackupIsToldWhenNoFolderIsChosen() {
        assertEquals("Off: everything, to a folder you sync", autoBackupSummary(Ui()))
        assertEquals("On, in the phone's own backup", autoBackupSummary(Ui(systemBackup = true)))
        assertEquals("Failing: too large", autoBackupSummary(Ui(systemBackup = true, systemBackupProblem = "too large")))
        // A folder chosen is what is told: its state is the page's own.
        assertEquals("On, none written yet", autoBackupSummary(Ui(systemBackup = true, backup = AutoBackup(at = null))))
    }

    private fun hubStatus(written: Long? = null, ok: Boolean? = null, why: String? = null, last: String? = null, record: String? = null) =
        HubBackupStatus("https://hub.example", 2uL, 90u, written, null, 0u, null, ok, why, last, record)

    @Test fun aHubBackupIsToldWhenSavedAndHowTheCheckWent() {
        assertEquals("Not saved yet", hubBackupLine(hubStatus()))
        assertEquals("Not saved: too little", hubBackupLine(hubStatus(last = "too little")))
        assertTrue(hubBackupLine(hubStatus(written = 1_800_000_000L)).startsWith("Saved "))
        assertTrue(hubBackupLine(hubStatus(written = 1_800_000_000L, ok = true)).endsWith(", last check ok"))
        assertTrue(hubBackupLine(hubStatus(written = 1_800_000_000L, ok = false, why = "gone")).endsWith(", last check failed: gone"))
    }

    @Test fun aHubBackupTellsALaterWriteAndAContractRecordThatWereNotSaved() {
        val saved = 1_800_000_000L
        assertTrue(hubBackupLine(hubStatus(written = saved, last = "it asks 5 sat")).endsWith(". Not saved since: it asks 5 sat"))
        assertTrue(hubBackupLine(hubStatus(written = saved, record = "refused")).endsWith(". Contract record not saved: refused"))
        val both = hubBackupLine(hubStatus(written = saved, ok = true, last = "it asks 5 sat", record = "refused"))
        assertTrue(both.contains(", last check ok. Not saved since: it asks 5 sat. Contract record not saved: refused"))
        assertEquals("Not saved: too little. Contract record not saved: refused", hubBackupLine(hubStatus(last = "too little", record = "refused")))
        assertEquals("Not saved yet. Contract record not saved: refused", hubBackupLine(hubStatus(record = "refused")))
        assertTrue(!hubBackupLine(hubStatus(written = saved, ok = true)).contains(". "))
    }

    @Test fun aLookAtHubsTellsWhatItFoundOrThatItFoundNothing() {
        val none = HubRestore(null, null, 0u, 0u, 0uL, emptyList(), emptyList(), 0u, 0u, emptyList())
        assertEquals("No backup of this wallet found at your hubs.", hubRestoreSummary(none))
        val found = HubRestore(1_800_000_000uL, "https://hub.example", 1u, 3u, 5_000_000uL, emptyList(), emptyList(), 0u, 0u, emptyList())
        assertTrue(hubRestoreSummary(found).startsWith("Found at hub.example, made "))
        assertTrue(hubRestoreSummary(found).endsWith(": 3 notes taken, 5,000 sat in all."))
    }

    @Test fun aLookTellsTheContractsItBroughtBackAndThatTheyAreHeldUnlessTheirRecoveryCame() {
        fun look(contracts: UInt, recoveries: UInt) =
            HubRestore(1_800_000_000uL, "https://hub.example", 1u, 3u, 5_000_000uL, emptyList(), emptyList(), contracts, recoveries, emptyList())
        assertEquals(null, hubRestoreContracts(look(0u, 0u)))
        assertFalse(hubRestoreHolds(look(0u, 0u)))
        assertEquals("1 contract brought back.", hubRestoreContracts(look(1u, 0u)))
        assertTrue(hubRestoreHolds(look(1u, 0u)))
        assertEquals("2 contracts brought back.", hubRestoreContracts(look(2u, 2u)))
        assertFalse(hubRestoreHolds(look(2u, 2u)))
        assertTrue(hubRestoreHolds(look(2u, 1u)))
    }
}
