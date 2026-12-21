/**
 * Runs the released Lumo Remote request builders and reply reader against a local Rust process.
 * All device data is synthetic. The test has no Android network, credentials or persistent state.
 */
package app.lumoremote

import java.io.File
import java.util.concurrent.TimeUnit
import org.json.JSONObject
import org.junit.After
import org.junit.Assert.*
import org.junit.Test

class LumoHomeContractTest {
    private val child = ProcessBuilder(requireNotNull(System.getenv("LUMO_CONTRACT"))).start()
    private val input = child.inputStream.bufferedReader()
    private val output = child.outputStream.bufferedWriter()
    private val calls = mutableListOf<String>()
    private var last = JSONObject()

    private fun exchange(method: String, path: String, body: JSONObject? = null): JSONObject {
        calls.add("$method $path")
        output.write(json("method" to method, "path" to path, "body" to body).toString())
        output.newLine()
        output.flush()
        return JSONObject(requireNotNull(input.readLine())).also { last = it }
    }

    private val device = Device(
        DeviceTransport { _, method, path, body ->
            val reply = exchange(method, path, body).getJSONObject("reply")
            val parsed = SmartCastClient.readReply(200, reply.toString().byteInputStream())
            DeviceReply(parsed, "")
        },
        Endpoint("invalid.example", SmartCastProtocol.TV_PORT),
    )

    private fun page(expect: String) {
        val screen = last.getJSONObject("screen")
        assertEquals(expect, screen.getString("page"))
        assertEquals(expect != "closed", screen.getBoolean("ready"))
    }

    private fun press(key: String, owner: String = "lumo") {
        val before = calls.size
        device.key(key, "tv")
        assertEquals(before + 1, calls.size)
        assertEquals("PUT /key_command/", calls.last())
        assertEquals(owner, last.getString("owner"))
    }

    @After
    fun close() {
        try {
            output.close()
            assertTrue(child.waitFor(5, TimeUnit.SECONDS))
            assertEquals(0, child.exitValue())
        } finally {
            child.destroyForcibly()
            input.close()
        }
    }

    @Test
    fun homeAndBothLocalAppsUseOnlyOrdinaryRemoteKeys() {
        press("home")
        page("home")
        press("down")
        press("ok")
        page("signal")
        press("back")
        page("home")
        press("right")
        press("ok")
        page("guide")
        press("exit")
        page("closed")
        press("back", "platform")
        press("home")
        press("ok")
        page("closed")
    }

    @Test
    fun allHandsetCodesKeepTheirOwnersAndBatchesStayWhole() {
        assertEquals(7345, SmartCastProtocol.TV_PORT)
        val keys = TvKey.entries.map { it.name.lowercase().replace('_', '-') } + (0..9).map { it.toString() }
        assertEquals(33, keys.size)
        for (name in keys) {
            press("home")
            press(name, if (name in listOf("home", "up", "down", "left", "right", "ok", "back", "exit"))
                "lumo" else "platform")
        }
        press("home")
        device.presses(listOf(3 to 0, 5 to 1))
        assertEquals("platform", last.getString("owner"))
        val start = calls.size
        device.type("1234567890123456A", back = 1)
        assertEquals(2, calls.size - start)
        assertEquals("platform", last.getString("owner"))
        page("home")
    }

    @Test
    fun listLeafModifyAndReadbackKeepNamesVisibilityAndHash() {
        assertEquals(DevicePower.ON, device.power())
        val sources = device.inputs()
        assertEquals("hdmi1", sources.single { it.selected }.id)
        assertFalse(sources.single { it.id == "hdmi2" }.availableOnRemote)
        assertFalse(sources.single { it.id == "hdmi3" }.availableOnRemote)
        assertEquals("Desk", sources.single { it.id == "hdmi5" }.label)
        val stale = device.leaf(INPUT)
        calls.clear()
        assertTrue(device.selectInput("hdmi5"))
        assertEquals(listOf("GET ${INPUT}s", "GET $INPUT", "PUT $INPUT", "GET ${INPUT}s"), calls)
        assertEquals("hdmi5", device.currentInputs(sources).single { it.selected }.id)
        val failure = assertThrows(RemoteException::class.java) {
            device.modify(INPUT, stale, "HDMI-1")
        }
        assertEquals("BLOCKED", failure.result)
        assertEquals("hdmi5", device.inputs().single { it.selected }.id)
        assertEquals(HdmiSignal("1080p", "120", "SDR"), device.hdmiSignal())
        press("home")
        press("left")
        press("ok")
        page("closed")
        assertEquals("hdmi4", device.inputs().single { it.selected }.id)

        // A later return to the original port must not revive an old request.
        assertTrue(device.selectInput("hdmi1"))
        assertEquals("BLOCKED", assertThrows(RemoteException::class.java) {
            device.modify(INPUT, stale, "HDMI-5")
        }.result)
        val current = device.leaf(INPUT)
        assertEquals(current.get("HASHVAL"), device.leaf(INPUT).get("HASHVAL"))
        for (label in listOf("Desk", "HDMI-2", "HDMI-3")) {
            assertEquals("BLOCKED", assertThrows(RemoteException::class.java) {
                device.modify(INPUT, current, label)
            }.result)
        }
        assertEquals("hdmi1", device.inputs().single { it.selected }.id)
    }

    @Test
    fun appIdentityIsHiddenAfterReturningToHdmi() {
        val app = CatalogApp("Example", AppPayload(5, "demo", null))
        val signal = CatalogApp("Signal info", AppPayload(5, "signal", null))
        val apps = mapOf("sample" to app, "signal" to signal,
            "other" to CatalogApp("Unknown", AppPayload(5, "other", null)))
        assertTrue(device.launch("sample", apps))
        page("guide")
        assertTrue(app.payload.matches(device.visibleApp()))
        assertFalse(AppPayload(3, "demo", null).matches(device.visibleApp()))
        assertEquals("BLOCKED", assertThrows(RemoteException::class.java) {
            device.launch("other", apps)
        }.result)
        page("guide")
        assertTrue(app.payload.matches(device.visibleApp()))
        assertTrue(device.launch("signal", apps))
        page("signal")
        assertTrue(signal.payload.matches(device.visibleApp()))
        assertFalse(app.payload.matches(device.visibleApp()))
        press("back")
        page("home")
        assertEquals(0, device.visibleApp().length())
        assertTrue(device.launch("sample", apps))
        press("exit")
        page("closed")
        assertEquals(0, device.visibleApp().length())
        assertTrue(device.launch("sample", apps))
        assertTrue(device.selectInput("hdmi1"))
        page("closed")
        calls.clear()
        assertEquals(0, device.visibleApp().length())
        assertEquals(listOf("GET ${INPUT}s"), calls)
    }

    @Test
    fun audioReadbackUsesBothMenusAndLeavesTheVolumeKeysWithThePlatform() {
        press("home")
        val start = calls.size
        assertEquals(VolumeReading(80, 100, true), device.readVolume("tv"))
        assertEquals(listOf("GET /menu_native/static/tv_settings/audio",
            "GET /menu_native/dynamic/tv_settings/audio"), calls.drop(start))
        assertEquals("Auto", device.value(TV_AUDIO + "tv_speakers"))
        assertEquals("On", device.value(TV_AUDIO + "volume_control_display"))
        assertEquals("On", device.value(TV_AUDIO + "mute"))
        val level = device.leaf(TV_AUDIO + "volume")
        assertEquals(80, level.getInt("VALUE"))
        assertFalse(writable(level))
        assertFalse(level.has("HASHVAL"))
        assertEquals("platform", exchange("PUT", TV_AUDIO + "volume", json("VALUE" to 20))
            .getString("owner"))
        press("volume-down", "platform")
        press("mute", "platform")
        page("home")
        press("exit")
        page("closed")
    }

    @Test
    fun menusPairingAndDeviceManagementStayOutsideHome() {
        val paths = File(requireNotNull(System.getenv("LUMO_TV_MENU"))).readLines()
            .drop(1).map { it.substringBefore('\t') }
        assertEquals(254, paths.toSet().size)
        for (name in paths) {
            for (kind in listOf("static", "dynamic")) {
                val path = "/menu_native/$kind/tv_settings/$name"
                val result = exchange("GET", path)
                val simulated = name in setOf("audio", "audio/volume", "audio/mute",
                    "audio/tv_speakers", "audio/volume_control_display") || path in listOf(INPUT, INPUT + "s",
                    "/menu_native/dynamic/tv_settings/system/system_information/tv_information")
                assertEquals(if (simulated) "fixture" else "platform", result.getString("owner"))
                if (!simulated) assertTrue(result.isNull("reply"))
            }
        }
        for (name in listOf("start", "pair", "cancel")) {
            val result = exchange("PUT", "/pairing/$name", JSONObject())
            assertEquals("platform", result.getString("owner"))
            assertTrue(result.isNull("reply"))
        }
        assertEquals("platform", exchange("GET", "/state/device/deviceinfo").getString("owner"))
    }
}
