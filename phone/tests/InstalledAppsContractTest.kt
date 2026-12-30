// SPDX-License-Identifier: GPL-2.0-or-later
package app.lumoremote

import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

/** The installed name, launch and new availability all come through the same paired connection. */
class InstalledAppsContractTest {
    @Test
    fun installedAppsKeepAPartialWebList() {
        val device = LumoPhoneContractTest().pair()
        val stock = StockPrograms()
        val root = File(requireNotNull(System.getenv("LUMO_LAB_WEB_APPS")))
        val good = File(root, "weather")
        val other = File(root, ".off-films")
        val pin = "lumo:web.films"
        fun read() = device.installedApps("paired", stock, emptyMap())
        fun refused() = assertThrows(IllegalStateException::class.java) { device.openInstalled(pin) { true } }

        // Only the fixture writes these two empty app folders. The client
        // sees names and availability exclusively through Phone Control.
        assertTrue(good.mkdirs())
        assertTrue(other.mkdir())
        try {
            File(good, "title").writeText("Weather")
            val partial = read()
            assertTrue(partial.lumo)
            assertFalse(partial.complete)
            assertTrue(partial.programs.any { it.id == "lumo:web.weather" && it.name == "Weather" })
            assertFalse(partial.programs.any { it.id == pin })
            refused()

            File(other, "title").writeText("Films")
            val repaired = read()
            assertTrue(repaired.complete)
            assertFalse(repaired.programs.single { it.id == pin }.enabled)
            refused()

            assertTrue(File(other, "title").delete())
            assertTrue(other.delete())
            val removed = read()
            assertTrue(removed.complete)
            assertFalse(removed.programs.any { it.id == pin })
            refused()
        } finally {
            File(good, "title").delete()
            good.delete()
            File(other, "title").delete()
            other.delete()
        }
    }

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
        fun store(installed: Boolean = false) {
            assertTrue(device.selectInput("lumohub"))
            phone.awaitHub("Apps and inputs", if (installed) "app.quickcount" else "store")
            if (installed) key("right", "Apps and inputs", "store")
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
        key("exit", "Apps and inputs", "app.quickcount")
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
        key("exit", "Apps and inputs", "app.quickcount")

        store(installed = true)
        key("ok", "Quick Count", "open")
        key("down", "Quick Count", "disable")
        key("down", "Quick Count", "remove")
        key("ok", "Remove app?", "back")
        key("down", "Remove app?", "remove")
        key("ok", "App Store", "quickcount")
        key("exit", "Apps and inputs", "store")
        assertNull(row())
        unavailable()
        assertEquals("lumohub", device.inputs().single { it.selected }.id)
        assertTrue(device.selectInput("hdmi5"))
        println("Quick Count appeared, honored Turn off, opened once and disappeared on removal.")
    }
}
