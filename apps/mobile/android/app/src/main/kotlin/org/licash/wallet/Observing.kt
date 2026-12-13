package org.licash.wallet

import kotlin.coroutines.AbstractCoroutineContextElement
import kotlin.coroutines.CoroutineContext
import org.licash.core.ProgressListener

/**
 * Whoever launched an action that wants to hear what the core is waiting
 * on, as it comes to it: carried in the coroutine's context across its
 * suspensions, so only that action's native calls are watched ([Engine]).
 * `onStage` is called on whatever thread the core is on.
 */
class Observing(private val onStage: (String) -> Unit) : AbstractCoroutineContextElement(Key) {
    companion object Key : CoroutineContext.Key<Observing>

    /** A stage reached: a failing observer never reaches the core. */
    fun say(label: String) {
        runCatching { onStage(label) }
    }

    /** What the core is given to tell its stages by. */
    val listener: ProgressListener by lazy {
        object : ProgressListener {
            override fun stage(label: String) = say(label)
        }
    }
}
