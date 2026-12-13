package org.licash.wallet.ui

import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Test
import org.licash.wallet.Observing

class ActionProgressTest {
    @Test
    fun stagesComeInOrderEachClosingTheLast() {
        val progress = ActionProgress()
        progress.stage("Contacting the hub", 1_000)
        progress.stage("Locking notes", 1_800)
        assertEquals(
            listOf(ActionStage("Contacting the hub", 1_000, 1_800), ActionStage("Locking notes", 1_800, null)),
            progress.stages,
        )
    }

    @Test
    fun theSameStageAgainOrABlankOneSaysNothingNew() {
        val progress = ActionProgress()
        progress.stage("Signing", 0)
        progress.stage("Signing", 500)
        progress.stage("  ", 600)
        assertEquals(listOf(ActionStage("Signing", 0, null)), progress.stages)
    }

    @Test
    fun aNewActionStartsAfreshAndIgnoresALateWordFromTheLast() {
        val progress = ActionProgress { 1_000L }
        val first = progress.begin()
        first.listener.stage("Contacting the hub")
        assertEquals(listOf("Contacting the hub"), progress.stages.map { it.label })
        val second = progress.begin()
        assertEquals(emptyList<ActionStage>(), progress.stages)
        first.say("Late")
        assertEquals(emptyList<ActionStage>(), progress.stages)
        second.say("Signing")
        assertEquals(listOf("Signing"), progress.stages.map { it.label })
    }

    @Test
    fun onlyTheLastFewStagesBeforeTheActiveOneAreShown() {
        val stages = listOf(
            ActionStage("A", 0, 1_000),
            ActionStage("B", 1_000, 2_500),
            ActionStage("C", 2_500, 3_000),
            ActionStage("D", 3_000, null),
        )
        val view = actionView(stages, now = 4_200, developer = false)
        assertEquals(listOf("B", "C"), view.prior.map { it.sentence() })
        assertEquals("D", view.active?.sentence())
    }

    @Test
    fun advancedModeSaysHowLongEachStageTookOrHasTaken() {
        val stages = listOf(ActionStage("Contacting the hub", 0, 800), ActionStage("Signing", 800, null))
        val view = actionView(stages, now = 2_000, developer = true)
        assertEquals(listOf("Contacting the hub (0.8 s)"), view.prior.map { it.sentence() })
        assertEquals("Signing (1.2 s)", view.active?.sentence())
        assertNull(actionView(stages, now = 2_000, developer = false).active?.took)
    }

    @Test
    fun noActiveStageOnceAllAreClosed() {
        val view = actionView(listOf(ActionStage("A", 0, 10)), now = 20, developer = false)
        assertNull(view.active)
        assertEquals(listOf("A"), view.prior.map { it.sentence() })
    }

    @Test
    fun aClockGoingBackNeverSaysANegativeDuration() {
        val view = actionView(listOf(ActionStage("A", 5_000, null)), now = 4_000, developer = true)
        assertEquals("A (0.0 s)", view.active?.sentence())
    }

    @Test
    fun theObserverTravelsInTheCoroutineContext() {
        val heard = mutableListOf<String>()
        val observing = Observing { heard += it }
        runBlocking(observing) {
            assertSame(observing, currentCoroutineContext()[Observing])
            currentCoroutineContext()[Observing]?.say("Signing")
        }
        assertEquals(listOf("Signing"), heard)
    }

    @Test
    fun aFailingObserverNeverReachesTheCore() {
        Observing { error("boom") }.say("Signing")
    }
}
