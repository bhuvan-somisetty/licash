package org.licash.wallet.ui

import android.os.SystemClock
import androidx.compose.runtime.Composable
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import org.licash.wallet.Observing

/** A stage of an action, from `at` until `ended`, or still going: `SystemClock` ms. */
data class ActionStage(val label: String, val at: Long, val ended: Long? = null)

/**
 * What the core says an action waits on, as it comes to it, the stages in
 * order. One per screen, a new action starting it afresh ([begin]). Fed from
 * any thread, read by the composition.
 */
class ActionProgress(private val clock: () -> Long = SystemClock::elapsedRealtime) {
    var stages: List<ActionStage> by mutableStateOf(emptyList())
        private set

    /** Which action the stages are of: a late word from an earlier one is ignored. */
    private var action = 0

    /** A new action: its stages from now, to pass as the context it is launched in. */
    @Synchronized
    fun begin(): Observing {
        stages = emptyList()
        val mine = ++action
        return Observing { label -> stage(mine, label, clock()) }
    }

    /** The action under way reached `label` at `now`; the same one again, or none, says nothing new. */
    @Synchronized
    internal fun stage(label: String, now: Long) = stage(action, label, now)

    @Synchronized
    private fun stage(of: Int, label: String, now: Long) {
        if (of != action || label.isBlank()) return
        val last = stages.lastOrNull()
        if (last != null && last.ended == null && last.label == label) return
        val closed = stages.map { if (it.ended == null) it.copy(ended = now) else it }
        stages = (closed + ActionStage(label, now)).takeLast(KEPT)
    }

    private companion object {
        /** More than shown, for nothing: a long action's early stages are forgotten. */
        const val KEPT = 12
    }
}

/** The progress of the actions of a screen. */
@Composable
fun rememberActionProgress(): ActionProgress = remember { ActionProgress() }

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
