package org.licash.wallet.ui

import android.os.SystemClock
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import org.licash.wallet.Observing

/** A stage of an action, from `at` until `ended`, or still going: `SystemClock` ms. */
data class ActionStage(val label: String, val at: Long, val ended: Long? = null)

/** How an action ended: it did what was asked, it goes on by itself, or it did not. */
enum class Ending { DONE, PENDING, FAILED }

/**
 * An action once over, frozen: `stages` as they went, closed, the `total`
 * from the action's start to its end, and how it ended. `owner` is
 * what the screen was showing when it ended: another shown without an
 * action in between dismisses it.
 */
data class ActionSummary(val stages: List<ActionStage>, val total: Long, val ending: Ending, val owner: Any? = null)

/**
 * What the core says an action waits on, as it comes to it, the stages in
 * order, and once over ([finish]) how it went, kept until the next action
 * ([begin]) or a dismissal. One per screen. Fed from any thread, read by
 * the composition.
 */
class ActionProgress(private val clock: () -> Long = SystemClock::elapsedRealtime) {
    var stages: List<ActionStage> by mutableStateOf(emptyList())
        private set

    /** The last action's end, frozen, once it has one. */
    var summary: ActionSummary? by mutableStateOf(null)
        private set

    /** Which action the stages are of: a late word from an earlier one is ignored. */
    internal var action by mutableIntStateOf(0)
        private set

    /** When the action under way began, or null with none under way. */
    private var startedAt: Long? = null

    /** The action ended: a word from it after that is ignored. */
    private var over = false

    /**
     * A new action: its stages from now, to pass as the context it is launched
     * in. One begun while another is under way is a step of it: its stages
     * follow those said so far, and the total counts from the first.
     */
    @Synchronized
    fun begin(): Observing {
        if (startedAt == null) {
            startedAt = clock()
            stages = emptyList()
        }
        summary = null
        over = false
        val mine = ++action
        return Observing { label -> stage(mine, label, clock()) }
    }

    /**
     * The action under way ends as `ending` at `now`: its summary is kept, and
     * later words are ignored. Not under way, nothing. The time before its
     * first stage is one of its own ([GETTING_READY]), so that the stages
     * add up to the total.
     */
    @Synchronized
    internal fun finish(ending: Ending, now: Long, owner: Any? = null) {
        val began = startedAt ?: return
        startedAt = null
        over = true
        val closed = stages.map { if (it.ended == null) it.copy(ended = now) else it }
        stages = closed
        val first = closed.firstOrNull()?.at
        val ready = if (first != null && first - began >= UNSAID_MS) listOf(ActionStage(GETTING_READY, began, first)) else emptyList()
        summary = ActionSummary(ready + closed, (now - began).coerceAtLeast(0), ending, owner)
    }

    /** What is shown has moved on from the last action's end: its summary goes. */
    @Synchronized
    fun dismiss() {
        summary = null
    }

    /**
     * Told each time what the screen shows may have changed: while `waiting`
     * an action goes on; once not, it ended (`failed`, `pending`, else done) as
     * what is shown, `owner`; and what is shown being another thing, with no
     * action in between, dismisses what the last one said.
     */
    @Synchronized
    fun settle(waiting: Boolean, failed: Boolean, pending: Boolean, owner: Any) {
        if (waiting) return
        if (startedAt != null) {
            finish(if (failed) Ending.FAILED else if (pending) Ending.PENDING else Ending.DONE, clock(), owner)
        } else if (summary?.owner != owner) {
            dismiss()
        }
    }

    /** The action under way reached `label` at `now`; the same one again, or none, says nothing new. */
    @Synchronized
    internal fun stage(label: String, now: Long) = stage(action, label, now)

    @Synchronized
    private fun stage(of: Int, label: String, now: Long) {
        if (of != action || over || label.isBlank()) return
        val last = stages.lastOrNull()
        if (last != null && last.ended == null && last.label == label) return
        val closed = stages.map { if (it.ended == null) it.copy(ended = now) else it }
        stages = (closed + ActionStage(label, now)).takeLast(KEPT)
    }

    internal companion object {
        /** More than any action has: a runaway one's early stages are forgotten. */
        private const val KEPT = 40

        /** What a summary calls the time before the first stage the core said. */
        const val GETTING_READY = "Getting ready"

        /** Less time than that before the first stage is not one of its own: it would read 0.0 s. */
        private const val UNSAID_MS = 100L
    }
}

/** The progress of the actions of a screen. */
@Composable
fun rememberActionProgress(): ActionProgress = remember { ActionProgress() }

/**
 * Settle even an action that completed before the next frame.
 */
@Composable
fun SettleActions(progress: ActionProgress, waiting: Boolean, failed: Boolean = false, pending: Boolean = false, owner: Any) {
    LaunchedEffect(progress, progress.action, waiting, failed, pending, owner) {
        progress.settle(waiting, failed, pending, owner)
    }
}

/** The progress of the screen shown, for the parts all its steps share. */
val LocalActionProgress = compositionLocalOf<ActionProgress?> { null }

/** The words of the stage going on, if one is: the only one shown while the action is under way. */
internal fun activeStage(stages: List<ActionStage>): String? = stages.lastOrNull()?.takeIf { it.ended == null }?.label

/** The total as said: how long, and only as far as known how it ended, never done for what did not. */
internal fun ActionSummary.totalSaid(): String = when (ending) {
    Ending.DONE -> "Took ${lasted(total)}"
    Ending.PENDING -> "Under way after ${lasted(total)}"
    Ending.FAILED -> "Failed after ${lasted(total)}"
}

/** What a finished action says of each stage, a line each, in any mode: `Contacting the hub (0.8 s)`. */
internal fun ActionSummary.stageLines(): List<String> =
    stages.map { "${it.label} (${lasted(((it.ended ?: it.at) - it.at).coerceAtLeast(0))})" }
