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

    /** A new action: its stages from now, to pass as the context it is launched in. One begun while another is under way is a step of it: the total counts from the first. */
    @Synchronized
    fun begin(): Observing {
        stages = emptyList()
        summary = null
        over = false
        if (startedAt == null) startedAt = clock()
        val mine = ++action
        return Observing { label -> stage(mine, label, clock()) }
    }

    /** The action under way ends as `ending` at `now`: its summary is kept, and later words are ignored. Not under way, nothing. */
    @Synchronized
    internal fun finish(ending: Ending, now: Long, owner: Any? = null) {
        val began = startedAt ?: return
        startedAt = null
        over = true
        val closed = stages.map { if (it.ended == null) it.copy(ended = now) else it }
        stages = closed
        summary = ActionSummary(closed, (now - began).coerceAtLeast(0), ending, owner)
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

    private companion object {
        /** More than any action has: a runaway one's early stages are forgotten. */
        const val KEPT = 40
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

/** One stage as said: its words, and in advanced mode how long it took, or has so far. */
internal data class ActionLine(val text: String, val took: String?)

/** The stage going on, and the few before it that are still worth showing. */
internal data class ActionView(val prior: List<ActionLine>, val active: ActionLine?)

/** How many stages before the active one are shown. */
internal const val ACTION_PRIOR_SHOWN = 2

/** `stages` as said at `now`: durations, in advanced mode (`developer`) only. */
internal fun actionView(stages: List<ActionStage>, now: Long, developer: Boolean): ActionView {
    fun say(s: ActionStage) = ActionLine(
        s.label,
        if (developer) lasted(((s.ended ?: now) - s.at).coerceAtLeast(0)) else null,
    )
    val active = stages.lastOrNull()?.takeIf { it.ended == null }
    val before = if (active == null) stages else stages.dropLast(1)
    return ActionView(before.takeLast(ACTION_PRIOR_SHOWN).map(::say), active?.let(::say))
}

/** A line of a stage said in words: `Contacting the hub (0.8 s)`, the time in advanced mode alone. */
internal fun ActionLine.sentence(): String = if (took == null) text else "$text ($took)"

/** The total as said: how long, and only as far as known how it ended, never done for what did not. */
internal fun ActionSummary.totalSaid(): String = when (ending) {
    Ending.DONE -> "Took ${lasted(total)}"
    Ending.PENDING -> "Under way after ${lasted(total)}"
    Ending.FAILED -> "Failed after ${lasted(total)}"
}

/** What a finished action says, a line each: in advanced mode (`developer`) every stage with how long it took, then the total, always. */
internal fun ActionSummary.lines(developer: Boolean): List<String> {
    val each = if (developer) stages.map { ActionLine(it.label, lasted(((it.ended ?: it.at) - it.at).coerceAtLeast(0))).sentence() } else emptyList()
    return each + totalSaid()
}
