package org.licash.wallet.ui

import android.os.SystemClock
import androidx.compose.animation.animateContentSize
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.KeyboardArrowDown
import androidx.compose.material.icons.filled.KeyboardArrowUp
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay

/**
 * A wait the user sees through: since when it lasts, while it does, and
 * how long the last one took once over. Times are `SystemClock` ms.
 */
class Wait {
    var since: Long? by mutableStateOf(null)
        private set
    var took: Long? by mutableStateOf(null)
        private set

    /**
     * The wait starts, or ends, at `now`: told each time it may have. A wait
     * that `failed` says nothing of how long it took: only that it failed.
     */
    fun turn(waiting: Boolean, now: Long, failed: Boolean = false) {
        val began = since
        if (waiting && began == null) {
            since = now
            took = null
        } else if (!waiting && began != null) {
            took = if (failed) null else now - began
            since = null
        } else if (!waiting && failed) {
            took = null
        }
    }

    /** What [Waited] says at `now`: the seconds so far, or in advanced mode (`developer`) how long it took, or nothing. */
    fun says(now: Long, developer: Boolean = false): String? =
        since?.let { ticking(((now - it) / 1000).toULong()) }
            ?: took?.takeIf { developer && it >= NOTICED_MS }?.let { "Took ${lasted(it)}" }

    private companion object {
        /** A wait shorter goes unsaid once over: nothing was waited on. */
        const val NOTICED_MS = 100L
    }
}

/** `ms` as said once over: `0.4 s` and `9.9 s`, then as a clock ticks them. */
fun lasted(ms: Long): String =
    if (ms < 10_000) "${ms / 1000}.${ms % 1000 / 100} s" else ticking((ms / 1000).toULong())

/** Whether advanced mode is on, for what only it says: set once at the root. */
val LocalDeveloper = compositionLocalOf { false }

/** The wait of a screen, `waiting` or not now, and `failed` if what it waited on did. */
@Composable
fun rememberWait(waiting: Boolean, failed: Boolean = false): Wait {
    val wait = remember { Wait() }
    // Once each time `waiting` or `failed` changes, before what reads it composes.
    remember(waiting, failed) { wait.turn(waiting, SystemClock.elapsedRealtime(), failed) }
    return wait
}

/** The wait of the screen shown, for the parts all its steps share. */
val LocalWait = compositionLocalOf<Wait?> { null }

/** Said while the work goes on without the screen: leaving it loses nothing. */
const val LEAVE_SCREEN = "You can leave this screen"

/**
 * What a wait shows, a line each, in order: the `stage` it is in, if the
 * caller knows one, the seconds, and that the screen may be left.
 */
internal fun waitLines(stage: String?, seconds: String, leave: Boolean): List<String> =
    listOfNotNull(stage, seconds, LEAVE_SCREEN.takeIf { leave })

/**
 * What is waited on, in one place: while it lasts, a spinner with the
 * `stage` it is in (only one the code knows), the seconds ticking, and,
 * `leave`, that the screen may be left because the work goes on without
 * it. With neither, just the seconds, softly. Under way with a `progress`, only
 * the stage going on. Once over, with a `progress` that kept the end of its
 * action, the total and how it ended, folding the time of each stage; else how long it took in advanced mode alone.
 * Nothing before any wait. The view's `Waited` (parts.tsx) says the same.
 */
@Composable
fun Waited(
    wait: Wait? = LocalWait.current,
    modifier: Modifier = Modifier,
    center: Boolean = false,
    stage: String? = null,
    leave: Boolean = false,
    progress: ActionProgress? = LocalActionProgress.current,
) {
    wait ?: return
    val developer = LocalDeveloper.current
    val since = wait.since
    val now by produceState(SystemClock.elapsedRealtime(), since) {
        while (since != null) {
            delay(1000 - (SystemClock.elapsedRealtime() - since) % 1000)
            value = SystemClock.elapsedRealtime()
        }
    }
    val colors = MaterialTheme.colorScheme
    val align = if (center) TextAlign.Center else null
    val over = if (since == null) progress?.summary else null
    if (over != null) {
        Summary(over, modifier, center)
        return
    }
    val says = wait.says(maxOf(now, since ?: 0L), developer) ?: return
    val active = if (since != null && progress != null) activeStage(progress.stages) else null
    if (active != null) {
        Steps(active, says, leave, modifier, align)
        return
    }
    if (since == null || (stage == null && !leave)) {
        Text(
            says,
            modifier = modifier.testTag("elapsed"),
            style = MaterialTheme.typography.bodySmall,
            color = colors.onSurfaceVariant,
            textAlign = align,
        )
        return
    }
    Row(modifier.testTag("waiting"), verticalAlignment = Alignment.CenterVertically) {
        CircularProgressIndicator(Modifier.size(16.dp), strokeWidth = 2.dp, trackColor = colors.outlineVariant)
        Column(Modifier.padding(start = 12.dp)) {
            for (line in waitLines(stage, says, leave)) {
                Text(
                    line,
                    modifier = if (line == says) Modifier.testTag("elapsed") else Modifier,
                    style = MaterialTheme.typography.bodySmall,
                    color = colors.onSurfaceVariant,
                    textAlign = align,
                )
            }
        }
    }
}

/**
 * How an action ended: the total, always. With stages, the total is a toggle,
 * closed at first and again for each new summary, that shows each stage and
 * how long it took.
 */
@Composable
private fun Summary(over: ActionSummary, modifier: Modifier, center: Boolean) {
    val colors = MaterialTheme.colorScheme
    val align = if (center) TextAlign.Center else null
    val lines = over.stageLines()
    var open by remember(over) { mutableStateOf(false) }
    Column(modifier.testTag("summary"), horizontalAlignment = if (center) Alignment.CenterHorizontally else Alignment.Start) {
        if (lines.isEmpty()) {
            SummaryText(over.totalSaid(), "elapsed", align)
            return@Column
        }
        Row(
            Modifier
                .clickable(onClickLabel = if (open) "Hide the steps" else "Show the steps", role = Role.Button) { open = !open }
                .semantics { stateDescription = if (open) "Expanded" else "Collapsed" }
                .padding(vertical = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            SummaryText(over.totalSaid(), "elapsed", align)
            Icon(
                if (open) Icons.Default.KeyboardArrowUp else Icons.Default.KeyboardArrowDown,
                contentDescription = null,
                modifier = Modifier.size(16.dp),
                tint = colors.onSurfaceVariant,
            )
        }
        if (open) {
            for (line in lines) SummaryText(line, "stage-summary", align)
        }
    }
}

@Composable
private fun SummaryText(text: String, tag: String, align: TextAlign?) {
    Text(
        text,
        modifier = Modifier.testTag(tag),
        style = MaterialTheme.typography.bodySmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        textAlign = align,
    )
}

/**
 * What the core is waiting on: a dot pulsing by the stage going on, then the
 * seconds so far and, `leave`, that the screen may be left. The stage is read
 * out as it changes, the seconds not.
 */
@Composable
private fun Steps(stage: String, seconds: String, leave: Boolean, modifier: Modifier, align: TextAlign?) {
    val colors = MaterialTheme.colorScheme
    val pulse by rememberInfiniteTransition(label = "stage").animateFloat(
        initialValue = 0.3f,
        targetValue = 1f,
        animationSpec = infiniteRepeatable(tween(700), RepeatMode.Reverse),
        label = "pulse",
    )
    Row(modifier.testTag("waiting").animateContentSize(), verticalAlignment = Alignment.CenterVertically) {
        Box(
            Modifier.size(10.dp).clip(CircleShape).background(colors.primary.copy(alpha = pulse))
                .clearAndSetSemantics {},
        )
        Column(Modifier.padding(start = 12.dp)) {
            Text(
                stage,
                modifier = Modifier.testTag("stage").semantics { liveRegion = LiveRegionMode.Polite },
                style = MaterialTheme.typography.bodyMedium,
                color = colors.onSurface,
                textAlign = align,
            )
            Text(
                seconds,
                modifier = Modifier.testTag("elapsed"),
                style = MaterialTheme.typography.bodySmall,
                color = colors.onSurfaceVariant,
                textAlign = align,
            )
            if (leave) {
                Text(
                    LEAVE_SCREEN,
                    style = MaterialTheme.typography.bodySmall,
                    color = colors.onSurfaceVariant,
                    textAlign = align,
                )
            }
        }
    }
}
