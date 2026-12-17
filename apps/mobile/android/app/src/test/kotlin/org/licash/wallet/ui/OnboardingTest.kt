package org.licash.wallet.ui

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import kotlinx.coroutines.runBlocking
import org.junit.Test
import org.licash.core.Hub
import org.licash.core.Network
import org.licash.core.Rate
import org.licash.wallet.Ui

class OnboardingTest {
    @Test
    fun the_networks_show_once_asked_for_and_never_hide_one_chosen() {
        assertFalse(networksShown(asked = false, Ui()))
        assertTrue(networksShown(asked = true, Ui()))
        // A test network chosen stays in sight, so it is never made unseen.
        assertTrue(networksShown(asked = false, Ui(network = Network.MUTINYNET)))
        assertTrue(networksShown(asked = false, Ui(developer = true)))
    }

    @Test
    fun the_chips_are_the_test_networks_and_mainnet_is_not_one() {
        assertFalse(TEST_NETWORK_CHIPS.contains(Network.BITCOIN))
        assertEquals(Network.entries.size - 1, TEST_NETWORK_CHIPS.size)
        assertTrue(TEST_NETWORK_CHIPS.contains(Network.MUTINYNET))
    }

    @Test
    fun a_wallet_that_cannot_be_opened_says_why_and_how_to_start_over() {
        val said = unopenedWords("A wallet of an earlier version, left as it is.")
        assertTrue(said.startsWith("A wallet of an earlier version, left as it is. To start over"))
        assertTrue(said.contains("clear this app's storage"))
        assertTrue(said.contains("lost"))
    }

    @Test
    fun networks_are_named_as_proper_nouns() {
        assertEquals(listOf("Bitcoin", "Signet", "Mutinynet", "Regtest"), Network.entries.map(::named))
    }

    @Test
    fun no_hub_found_for_a_first_one_says_where_to_get_one_on_any_network() {
        assertEquals(NONE_AVAILABLE, noneFound(none = true))
        // A wallet with a hub already: only "None found".
        assertNull(noneFound(none = false))
        // Nothing says a network has no hubs: that is for discovery to find.
        assertFalse(NONE_AVAILABLE.contains("test network"))
    }

    @Test
    fun no_hub_found_for_a_first_one_names_the_wallets_network() {
        assertEquals("No hubs found on mainnet", noHubsOn(Network.BITCOIN))
        assertEquals("No hubs found on Signet", noHubsOn(Network.SIGNET))
        assertEquals("No hubs found on Mutinynet", noHubsOn(Network.MUTINYNET))
        assertEquals("No hubs found on Regtest", noHubsOn(Network.REGTEST))
    }

    private fun reached(url: String) = Hub(
        url = url, feeBaseMsat = 0uL, feeOutputMsat = 0uL, silent = false, mailbox = false,
        lockFee = Rate(0uL, 0uL), refundFee = Rate(0uL, 0uL), contracts = null,
    )

    @Test
    fun every_recommended_hub_is_added_and_a_failure_does_not_stop_the_rest() = runBlocking {
        val a = Known("https://a.example", "a")
        val b = Known("https://b.example", "b")
        val c = Known("https://c.example", "c")
        val asked = mutableListOf<String>()
        val problem = addRecommended(listOf(a, b, c)) {
            asked += it.url
            if (it == b) Result.failure(IllegalStateException("down")) else Result.success(reached(it.url))
        }
        assertEquals(listOf(a.url, b.url, c.url), asked)
        assertTrue(problem!!.startsWith("b.example: "))
        assertFalse(problem.contains("a.example"))
        assertFalse(problem.contains("c.example"))
        assertNull(addRecommended(listOf(a)) { Result.success(reached(it.url)) })
        // None recommended: nothing asked, nothing said.
        assertNull(addRecommended(emptyList()) { error("not asked") })
    }

    @Test
    fun a_hub_is_recommended_on_mutinynet_only() {
        assertEquals(listOf("https://hub.licash-mutinynet.sgn.space"), recommendedHubs(Network.MUTINYNET).map { it.url })
        for (network in listOf(Network.BITCOIN, Network.SIGNET, Network.REGTEST)) {
            assertTrue(recommendedHubs(network).isEmpty())
        }
    }
}
