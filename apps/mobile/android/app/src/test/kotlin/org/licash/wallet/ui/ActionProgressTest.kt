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

    private fun clocked(now: LongArray) = ActionProgress { now[0] }

    @Test
    fun anActionOverKeepsItsStagesAndTotalFrozen() {
        val now = longArrayOf(1_000)
        val progress = clocked(now)
        val observing = progress.begin()
        now[0] = 1_200
        observing.say("Contacting the hub")
        now[0] = 2_000
        observing.say("Signing")
        now[0] = 4_450
        progress.settle(waiting = false, failed = false, pending = false, owner = "done")
        val summary = progress.summary!!
        assertEquals(Ending.DONE, summary.ending)
        assertEquals(3_450L, summary.total)
        assertEquals(
            listOf(ActionStage("Contacting the hub", 1_200, 2_000), ActionStage("Signing", 2_000, 4_450)),
            summary.stages,
        )
        now[0] = 9_000
        progress.settle(waiting = false, failed = false, pending = false, owner = "done")
        assertEquals(summary, progress.summary)
    }

    @Test
    fun theTotalIsAlwaysSaidAndTheStagesInAdvancedModeAlone() {
        val summary = ActionSummary(
            listOf(ActionStage("Contacting the hub", 0, 800), ActionStage("Signing", 800, 3_450)),
            total = 3_450,
            ending = Ending.DONE,
        )
        assertEquals(listOf("Took 3.4 s"), summary.lines(developer = false))
        assertEquals(
            listOf("Contacting the hub (0.8 s)", "Signing (2.6 s)", "Took 3.4 s"),
            summary.lines(developer = true),
        )
    }

    @Test
    fun aPendingOrFailedActionNeverSaysItWasDone() {
        val stages = listOf(ActionStage("Signing", 0, 16_000))
        assertEquals(
            listOf("Signing (16 s)", "Under way after 16 s"),
            ActionSummary(stages, 16_000, Ending.PENDING).lines(developer = true),
        )
        assertEquals(listOf("Failed after 16 s"), ActionSummary(stages, 16_000, Ending.FAILED).lines(developer = false))
    }

    @Test
    fun aFailureAndAPendingEndAreSettledAsSuch() {
        val now = longArrayOf(0)
        val progress = clocked(now)
        progress.begin()
        now[0] = 500
        progress.settle(waiting = false, failed = true, pending = true, owner = "x")
        assertEquals(Ending.FAILED, progress.summary?.ending)
        progress.begin()
        now[0] = 900
        progress.settle(waiting = false, failed = false, pending = true, owner = "x")
        assertEquals(Ending.PENDING, progress.summary?.ending)
        assertEquals(400L, progress.summary?.total)
    }

    @Test
    fun whileWaitingNothingIsFrozen() {
        val progress = ActionProgress { 0L }
        progress.begin()
        progress.settle(waiting = true, failed = false, pending = false, owner = "x")
        assertNull(progress.summary)
    }

    @Test
    fun aLateWordAfterTheEndIsIgnored() {
        val now = longArrayOf(0)
        val progress = clocked(now)
        val observing = progress.begin()
        observing.say("Signing")
        now[0] = 700
        progress.settle(waiting = false, failed = false, pending = false, owner = "x")
        now[0] = 5_000
        observing.say("Sending to the mailbox")
        assertEquals(listOf(ActionStage("Signing", 0, 700)), progress.stages)
        assertEquals(listOf(ActionStage("Signing", 0, 700)), progress.summary?.stages)
    }

    @Test
    fun theNextActionClearsTheSummaryAndIgnoresALateWordFromTheLast() {
        val progress = ActionProgress { 100L }
        val first = progress.begin()
        progress.settle(waiting = false, failed = false, pending = false, owner = "x")
        assertEquals(Ending.DONE, progress.summary?.ending)
        val second = progress.begin()
        assertNull(progress.summary)
        first.say("Late")
        assertEquals(emptyList<ActionStage>(), progress.stages)
        second.say("Signing")
        assertEquals(listOf("Signing"), progress.stages.map { it.label })
    }

    @Test
    fun anotherThingShownWithoutAnActionDismissesTheSummary() {
        val progress = ActionProgress { 0L }
        progress.begin()
        progress.settle(waiting = false, failed = false, pending = false, owner = "Paid")
        progress.settle(waiting = false, failed = false, pending = false, owner = "Paid")
        assertEquals(Ending.DONE, progress.summary?.ending)
        progress.settle(waiting = false, failed = false, pending = false, owner = "Looking")
        assertNull(progress.summary)
    }

    @Test
    fun anActionBegunInTheMiddleOfAnotherCountsTheTotalFromTheFirst() {
        val now = longArrayOf(1_000)
        val progress = clocked(now)
        progress.begin()
        now[0] = 3_000
        progress.begin()
        now[0] = 4_000
        progress.settle(waiting = false, failed = false, pending = false, owner = "x")
        assertEquals(3_000L, progress.summary?.total)
    }

    @Test
    fun withNoActionUnderWayNothingIsFrozen() {
        val progress = ActionProgress { 0L }
        progress.settle(waiting = false, failed = false, pending = false, owner = "x")
        assertNull(progress.summary)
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
