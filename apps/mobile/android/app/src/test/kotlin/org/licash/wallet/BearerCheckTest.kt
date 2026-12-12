package org.licash.wallet

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.licash.core.BearerItem
import org.licash.core.BearerStatus
import org.licash.core.LicashException

class BearerCheckTest {
    @Test
    fun a_round_looks_into_waiting_notes_at_most_once_every_five_minutes() {
        // Never yet: the first round that finds one waiting.
        assertTrue(bearerCheckDue(0L, 5_000L))
        assertFalse(bearerCheckDue(1_000L, 1_000L + BEARER_CHECK_MS - 1))
        assertTrue(bearerCheckDue(1_000L, 1_000L + BEARER_CHECK_MS))
    }

    @Test
    fun a_look_no_hub_answered_is_made_again_sooner_up_to_the_usual_wait() {
        assertEquals(BEARER_CHECK_MS, bearerWait(0))
        assertEquals(30_000L, bearerWait(1))
        assertEquals(60_000L, bearerWait(2))
        assertEquals(120_000L, bearerWait(3))
        assertEquals(240_000L, bearerWait(4))
        assertEquals(BEARER_CHECK_MS, bearerWait(5))
        assertEquals(BEARER_CHECK_MS, bearerWait(500))
        assertTrue(bearerCheckDue(1_000L, 1_000L + bearerWait(1), bearerWait(1)))
        assertFalse(bearerCheckDue(1_000L, 1_000L + bearerWait(1) - 1, bearerWait(1)))
    }

    private fun note(state: BearerStatus, checkedAt: Long?, made: Boolean = true) = BearerItem(
        id = "ab", made = made, hub = "https://hub.example", amountMsat = 5_000_000uL, state = state, text = null,
        createdAt = 1L, checkedAt = checkedAt, settledAt = null, reason = null,
    )

    @Test
    fun a_note_the_hub_did_not_answer_for_is_unheard_never_taken() {
        assertTrue(bearersUnheard(listOf(note(BearerStatus.WAITING, null)), 100L))
        assertTrue(bearersUnheard(listOf(note(BearerStatus.WAITING, 99L)), 100L))
        assertFalse(bearersUnheard(listOf(note(BearerStatus.WAITING, 100L)), 100L))
        assertFalse(bearersUnheard(listOf(note(BearerStatus.CLAIMED, null)), 100L))
        assertFalse(bearersUnheard(listOf(note(BearerStatus.WAITING, null, made = false)), 100L))
        assertFalse(bearersUnheard(emptyList(), 100L))
    }

    @Test
    fun a_note_taken_by_someone_is_said_plainly() {
        assertEquals("Someone already took this bearer note.", explain(LicashException.BearerClaimed()))
    }
}
