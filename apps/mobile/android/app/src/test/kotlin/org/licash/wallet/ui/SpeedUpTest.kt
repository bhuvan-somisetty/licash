package org.licash.wallet.ui

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.licash.core.Activity
import org.licash.core.CoinSent
import org.licash.core.Details
import org.licash.core.Kind
import org.licash.core.Onchain
import org.licash.core.SpeedUpQuote
import org.licash.core.State

class SpeedUpTest {
    private fun line(kind: Kind, state: State = State.PENDING, detail: String = "") =
        Activity(id = "a", kind = kind, state = state, amountMsat = 1_000_000uL, feeMsat = 0uL, detail = detail, at = null)

    private fun sentOnchain(height: UInt?) =
        Details.SentOnchain("bc1q", Onchain(txid = "t", fee = 300uL, height = height, confirmations = if (height == null) 0u else 1u))

    private fun moved() = Details.Moved(
        hub = "https://hub.example", hash = "h", provider = null, pays = null, address = "bc1q", payment = null,
        depth = 2u, fundBy = null, timeout = null, refund = null, cameBack = null, refundBlocks = null, waiting = false,
    )

    @Test
    fun a_coin_sent_in_no_block_yet_can_be_sped_up_and_one_in_a_block_cannot() {
        assertTrue(speedUpOffered(line(Kind.SENT_ONCHAIN), sentOnchain(null)))
        assertFalse(speedUpOffered(line(Kind.SENT_ONCHAIN), sentOnchain(800_000u)))
        assertFalse(speedUpOffered(line(Kind.SENT_ONCHAIN, State.DONE), sentOnchain(null)))
        assertFalse(speedUpOffered(line(Kind.SENT_ONCHAIN), null))
    }

    @Test
    fun only_a_refund_on_its_way_can_be_sped_up() {
        val txid = "ab".repeat(32)
        assertTrue(speedUpOffered(line(Kind.MOVED, State.FAILED, "refund $txid on its way"), moved()))
        assertFalse(speedUpOffered(line(Kind.MOVED, State.FAILED, "refunded in $txid"), moved()))
        assertFalse(speedUpOffered(line(Kind.MOVED, State.PENDING, "waiting"), moved()))
    }

    @Test
    fun the_quote_says_the_fee_now_the_new_fee_and_what_arrives() {
        val quote = SpeedUpQuote(amount = 99_000uL, fee = 1_500uL, paidFee = 500uL, feeRate = 9.5)
        assertEquals(
            listOf(
                QuoteRow("Fee now", "500 sat", "speed-up-now"),
                QuoteRow("New fee", "1,500 sat", "speed-up-fee"),
                QuoteRow("Arrives", "99,000 sat", "speed-up-arrives"),
            ),
            speedUpRows(quote),
        )
    }

    @Test
    fun a_speed_up_the_network_has_not_taken_is_under_way_not_failed() {
        assertEquals(CoinOutcome(true, "Sped up", "It confirms sooner now."), speedUpOutcome(CoinSent("t", true)))
        assertEquals(CoinOutcome(false, "Speeding up", SPEED_UP_SENDING_SAYS), speedUpOutcome(CoinSent("t", false)))
    }
}
