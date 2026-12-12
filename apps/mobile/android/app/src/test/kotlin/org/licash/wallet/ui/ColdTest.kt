package org.licash.wallet.ui

import java.time.ZoneId
import java.time.ZonedDateTime
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.licash.core.ColdPlanned
import org.licash.core.ColdPrivacySettings

class ColdTest {
    @Test
    fun an_xpub_needs_its_kind_of_address_chosen_and_a_zpub_does_not() {
        assertTrue(needsScript(" xpub6BgBgses"))
        assertTrue(needsScript("tpubD6NzVbkr"))
        assertFalse(needsScript("zpub6rFR7y4Q"))
        assertFalse(needsScript("vpub5Y6cjg78"))
        assertFalse(needsScript(""))
    }

    @Test
    fun rules_are_taken_only_when_each_makes_sense() {
        assertEquals(ColdForm(1_000_000uL, 0uL, 1.0), coldForm("1,000,000", "", "1"))
        assertEquals(ColdForm(500uL, 200uL, 0.5), coldForm("500", "200", "0.5"))
        // Keeping more than the threshold, or a fee limit of nothing or more than all.
        assertNull(coldForm("500", "600", "1"))
        assertNull(coldForm("500", "0", "0"))
        assertNull(coldForm("500", "0", "101"))
        assertNull(coldForm("", "0", "1"))
        assertNull(coldForm("five", "0", "1"))
    }

    private val tpub =
        "tpubD6NzVbkrYhZ4XgiXtGrdW5XDAPFCL9h7we1vwNCpn8tGbBcgfVYjXyhWo4E1xkh56hjod1RhGjxbaTLV3X4FyWuejifB9jusQ46QzG87VKp"

    @Test
    fun a_scanned_code_must_be_a_single_public_key() {
        assertEquals(tpub, coldKeyIn(tpub))
        assertNull(coldKeyIn("wsh(sortedmulti(2,$tpub/0/*,$tpub/1/*))"))
        assertNull(coldKeyIn("tr($tpub/0/*)"))
        assertNull(coldKeyIn("bitcoin:bc1qar0srrr7xfkvy5l643lydnw9re59gtzzwf5mdq"))
        assertNull(coldKeyIn("xpub6BgBgses"))
    }

    @Test
    fun a_zpub_names_native_segwit_whatever_was_chosen_and_an_xpub_what_was_chosen() {
        assertEquals("wpkh", coldScriptFor("zpub6rFR7y4Q", "tr"))
        assertEquals("tr", coldScriptFor("xpub6BgBgses", "tr"))
        assertEquals("Taproot (bc1p)", coldScriptName("tr"))
        assertEquals("Native segwit (bc1q)", coldScriptName("wpkh"))
    }

    @Test
    fun the_destination_is_to_be_checked_unless_the_same_key_and_kind_stay() {
        assertTrue(destinationChanged(null, null, "xpubA", "wpkh"))
        assertTrue(destinationChanged("xpubA", "wpkh", "xpubB", "wpkh"))
        assertTrue(destinationChanged("xpubA", "wpkh", "xpubA", "tr"))
        assertFalse(destinationChanged("xpubA", "wpkh", " xpubA ", "wpkh"))
    }

    private fun settings(
        minDelay: UInt? = 3600u,
        maxDelay: UInt? = 86_400u,
        minAmount: ULong? = 600_000uL,
        maxAmount: ULong? = 780_000uL,
    ) = ColdPrivacySettings(minDelay, maxDelay, minAmount, maxAmount, 2_000_000uL)

    @Test
    fun the_wait_is_said_in_hours_or_minutes() {
        assertEquals("Waits 1 to 24 hours", coldDelayText(settings()))
        assertEquals("Waits 30 to 90 minutes", coldDelayText(settings(1800u, 5400u)))
        assertEquals("Waits 30 minutes to 24 hours", coldDelayText(settings(1800u, 86_400u)))
        assertEquals("Waits 2 hours", coldDelayText(settings(7200u, 7200u)))
        assertEquals("Waits up to 1 hour", coldDelayText(settings(null, 3600u)))
        assertEquals("No wait", coldDelayText(settings(null, null)))
        assertEquals("No wait", coldDelayText(settings(0u, 0u)))
    }

    @Test
    fun the_amount_is_a_range_or_all_but_what_is_kept() {
        assertEquals("600,000 to 780,000 sat", coldAmountText(settings()))
        assertEquals("All but what is kept", coldAmountText(settings(minAmount = null, maxAmount = null)))
    }

    @Test
    fun the_next_withdrawal_says_when_and_how_much() {
        val zone = ZoneId.of("UTC")
        val now = ZonedDateTime.of(2026, 12, 12, 9, 0, 0, 0, zone)
        val soon = ZonedDateTime.of(2026, 12, 12, 15, 5, 0, 0, zone).toEpochSecond()
        val later = ZonedDateTime.of(2026, 12, 13, 8, 30, 0, 0, zone).toEpochSecond()
        assertEquals("600,000 sat after 3:05 PM", coldPlanText(ColdPlanned(soon, 600_000uL), now.toInstant(), zone))
        assertEquals("All but what is kept after Dec 13, 8:30 AM", coldPlanText(ColdPlanned(later, null), now.toInstant(), zone))
    }

    @Test
    fun the_rules_say_when_withdrawals_start_and_what_pauses_them() {
        val preview = coldRulePreview(ColdForm(1_000_000uL, 200_000uL, 1.0))
        assertTrue(preview.contains("Above 1,000,000 sat"))
        assertTrue(preview.contains("over 200,000 sat"))
        assertTrue(preview.contains("Minimum withdrawal: 800,000 sat"))
        assertTrue(preview.contains("fees exceed 1.0%"))
        assertTrue(preview.contains("no single hub"))
        val varied = coldRulePreview(ColdForm(1_000_000uL, 200_000uL, 1.0), privacy = true)
        assertTrue(varied.contains("random time"))
        assertTrue(varied.contains("excess over 200,000 sat"))
        assertFalse(varied.contains("Minimum withdrawal"))
    }
}
