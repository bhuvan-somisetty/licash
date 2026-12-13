package org.licash.wallet.ui

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch
import org.licash.core.Activity
import org.licash.core.CoinSent
import org.licash.core.Details
import org.licash.core.Kind
import org.licash.core.SpeedUpQuote
import org.licash.core.State
import org.licash.wallet.Engine
import org.licash.wallet.explain
import org.licash.wallet.sat

// Paying the miners more for a transaction in no block yet: a coin sent
// whole, or the refund of a deposit, on its way. The cost is shown first,
// and what is shown is what is paid: the wallet makes it again at the rate
// of that quote. Waiting instead costs nothing, so nothing here presses.

internal const val SPEED_UP = "Speed up"
internal const val SPEED_UP_SAYS = "Pay the miners more so it confirms sooner. Or wait: it confirms at its current fee, only later."
internal const val SPEED_UP_FINAL = "The new fee cannot be taken back."

/** Said of a speed-up the network has not taken yet: the wallet broadcasts it again by itself. */
internal const val SPEED_UP_SENDING_SAYS = "Bitcoin did not take it yet. The app tries again on its own."

/**
 * Whether a line can be sped up: a coin sent whole, in no block yet, or a
 * deposit's refund on its way (the core's `detail` of the move says so).
 * The core refuses the rest, in a sentence, whatever is offered.
 */
internal fun speedUpOffered(activity: Activity, details: Details?): Boolean = when (details) {
    is Details.SentOnchain ->
        activity.kind == Kind.SENT_ONCHAIN && activity.state == State.PENDING && details.tx.height == null
    is Details.Moved ->
        activity.kind == Kind.MOVED && activity.detail.startsWith("refund ") && activity.detail.endsWith(" on its way")
    else -> false
}

/** What the quote shows, in order: the fee now, the new fee, and what arrives. */
internal fun speedUpRows(quote: SpeedUpQuote): List<QuoteRow> = listOf(
    QuoteRow("Fee now", sat(quote.paidFee), "speed-up-now"),
    QuoteRow("New fee", sat(quote.fee), "speed-up-fee"),
    QuoteRow("Arrives", sat(quote.amount), "speed-up-arrives"),
)

/** How speeding up ended: `done`, or under way (not a failure) while the network has not taken it. */
internal fun speedUpOutcome(sent: CoinSent): CoinOutcome =
    if (sent.sent) CoinOutcome(true, "Sped up", "It confirms sooner now.") else CoinOutcome(false, "Speeding up", SPEED_UP_SENDING_SAYS)

/**
 * Speeding up the line `id`: its cost read at once, then, confirmed, made.
 * `done` is told once it is, whichever way the sheet is left: a send's line
 * is a new one then.
 */
@Composable
internal fun SpeedUpSheet(engine: Engine, id: String, dismiss: () -> Unit, done: () -> Unit) {
    val scope = rememberCoroutineScope()
    val feel = rememberFeel()
    var quote by remember { mutableStateOf<SpeedUpQuote?>(null) }
    var sent by remember { mutableStateOf<CoinSent?>(null) }
    var sending by remember { mutableStateOf(false) }
    var reading by remember { mutableStateOf(true) }
    var error by remember { mutableStateOf<String?>(null) }
    val wait = rememberWait(sending || reading, failed = error != null)
    val progress = rememberActionProgress()
    SettleActions(progress, sending || reading, failed = error != null, owner = "speed-up")
    fun read() {
        error = null
        reading = true
        scope.launch(progress.begin()) {
            engine.speedUpQuote(id)
                .onSuccess { quote = it }
                .onFailure { error = explain(it) }
            reading = false
        }
    }
    LaunchedEffect(id) { read() }
    val leave = { if (sent != null) done() else dismiss() }
    Sheet(SPEED_UP, dismiss = leave, dismissable = !sending) {
        val finished = sent
        val shown = quote
        if (finished != null) {
            val outcome = speedUpOutcome(finished)
            Column(Modifier.testTag("speed-up-outcome")) {
                Text(outcome.title, modifier = Modifier.testTag("speed-up-result"), style = MaterialTheme.typography.headlineSmall)
                Say(outcome.line)
                BigButton("Done", Modifier.fillMaxWidth().testTag("speed-up-done"), onClick = leave)
            }
            return@Sheet
        }
        Column(Modifier.testTag("speed-up")) {
            Say(SPEED_UP_SAYS)
            if (shown != null) {
                speedUpRows(shown).forEach { row -> Line(row.label, row.value, tag = row.tag, share = null) }
                Spacer(Modifier.height(8.dp))
                Say(SPEED_UP_FINAL)
            }
            error?.let { Problem(it) }
            if (shown != null) {
                BigButton(
                    if (sending) "Speeding up…" else SPEED_UP,
                    Modifier.fillMaxWidth().testTag("speed-up-confirm"),
                    busy = sending,
                ) {
                    sending = true
                    error = null
                    scope.launch(progress.begin()) {
                        engine.speedUp(id, shown.feeRate)
                            .onSuccess { sent = it; feel.confirm() }
                            .onFailure { error = explain(it); feel.reject() }
                        sending = false
                    }
                }
                Waited(wait, progress = progress)
            } else {
                Waited(wait, progress = progress)
                if (!reading) BigButton("Try again", Modifier.fillMaxWidth().testTag("speed-up-retry")) { read() }
            }
            Spacer(Modifier.height(12.dp))
            if (!sending) BigButton("Not now", Modifier.fillMaxWidth().testTag("speed-up-cancel"), quiet = true, onClick = dismiss)
        }
    }
}
