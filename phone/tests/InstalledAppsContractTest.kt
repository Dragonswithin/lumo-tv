// SPDX-License-Identifier: GPL-2.0-or-later
package app.lumoremote

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

/** The installed name, launch and new availability all come through the same paired connection. */
class InstalledAppsContractTest {
    @Test
    fun installedAppsFollowTheStore() {
        val phone = LumoPhoneContractTest()
        val device = phone.pair()
        val stock = StockPrograms()
        val id = "lumo:app.quickcount"
        fun read() = device.installedApps("paired", stock, emptyMap()).also {
            assertTrue(it.lumo && it.complete)
        }
        fun row() = read().programs.singleOrNull { it.id == id }
        fun key(name: String, page: String, focus: String) {
            device.key(name, "tv")
            phone.awaitHub(page, focus)
        }
        fun store() {
            assertTrue(device.selectInput("lumohub"))
            phone.awaitHub("Watch", "return")
            key("down", "Watch", "store")
            key("ok", "App Store", "lanternbay")
            key("down", "App Store", "quickcount")
        }
        fun unavailable() {
            assertThrows(IllegalStateException::class.java) { device.openInstalled(id) { true } }
        }

        assertTrue(device.selectInput("hdmi5"))
        assertNull(row())
        store()
        key("ok", "Quick Count", "install")
        key("ok", "Quick Count", "open")
        key("down", "Quick Count", "disable")
        key("ok", "Quick Count", "enable")
        assertFalse(requireNotNull(row()).available)
        unavailable()
        phone.awaitHub("Quick Count", "enable")
        key("ok", "Quick Count", "open")
        device.key("exit", "tv")
        val installed = requireNotNull(row())
        assertEquals("Quick Count", installed.pinLabel)
        assertTrue(installed.available)
        assertNull(read().active)
        assertTrue(device.openInstalled(installed.id) { true })
        phone.awaitHub("Quick Count", "button0")
        assertEquals(installed.id, read().active)
        key("down", "Quick Count", "button1")
        assertTrue(device.openInstalled(installed.id) { true })
        phone.awaitHub("Quick Count", "button1")
        device.key("exit", "tv")

        store()
        key("ok", "Quick Count", "open")
        key("down", "Quick Count", "disable")
        key("down", "Quick Count", "remove")
        key("ok", "Remove app?", "back")
        key("down", "Remove app?", "remove")
        key("ok", "App Store", "quickcount")
        device.key("exit", "tv")
        assertNull(row())
        unavailable()
        assertEquals("hdmi5", device.inputs().single { it.selected }.id)
        println("Quick Count appeared, honored Turn off, opened once and disappeared on removal.")
    }
}
