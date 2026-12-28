package dev.stoat.mobile

import org.junit.Assert.*
import org.junit.Test

class SyncStateTest {
    @Test
    fun foregroundSchedulingStopsWhenIdleAndHonorsSyncDeadlines() {
        val guest = Workspace(connection = "unpaired")
        assertNull(guest.nextDelay())
        val account = guest.copy(account = AccountInfo(expiresAt = 9000), syncSignedIn = true)
        assertEquals(9_000_000L, account.nextDelay(1000L))
        val local = account.copy(cloud = SyncState(8, "changed", automatic = true, wakeMs = 3000L))
        assertEquals(3000L, local.nextDelay(1000L))
        assertEquals(120L, local.copy(connection = "connected", terminal = true).nextDelay(1000L))
        val busy = guest.copy(cloud = SyncState(8, "checking", wakeMs = 150L))
        assertEquals(150L, busy.nextDelay())
        assertTrue(busy.cloud!!.blocksFile)
        assertFalse(local.cloud!!.blocksFile)
    }
}
