// SPDX-License-Identifier: GPL-2.0-or-later
/**
 * Lets Lumo Remote set up and control Lumo TV as it does with a TV at home. handset.sh runs this in
 * a copy of the app. The setup, the menus, the keys, the encryption and the check of the certificate
 * are the app's own code, and lumo-phone answers over a real connection. Only two things are
 * missing: Android's choice of a network, and the TV's chips. The PIN comes from a file instead of
 * the screen. Each test pairs the phone again.
 */
package app.lumoremote

import java.io.File
import java.net.Proxy
import java.net.UnixDomainSocketAddress
import java.net.URL
import java.nio.channels.Channels
import java.nio.channels.SocketChannel
import javax.net.ssl.HttpsURLConnection
import javax.net.ssl.SSLHandshakeException
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

class LumoPhoneContractTest {
    private val host = requireNotNull(System.getenv("LUMO_TV_HOST"))
    private val screen = File(requireNotNull(System.getenv("LUMO_TV_PIN")))
    private val lan = Lan()
    private val store = DeviceStore(MemoryFile(), { "contract-phone" }, { null }, {})
    private val setup = DeviceSetup(lan, store) { 10L }

    /** What SmartCastClient does, on the only network that there is. */
    private class Lan : SetupNetwork by SetupDisplay() {
        private val known = HashMap<String, PinnedTls>()

        override fun deviceName() = "Lumo Remote"

        override fun lanAddress(input: String) = input

        override fun exchange(
            device: Endpoint,
            method: String,
            path: String,
            body: JSONObject?,
        ): DeviceReply {
            val tls = device.pin?.let { known.getOrPut(it) { PinnedTls(it) } } ?: PinnedTls(null)
            val url = URL("https", device.host, device.port, path)
            val connection = url.openConnection(Proxy.NO_PROXY) as HttpsURLConnection
            connection.instanceFollowRedirects = false
            connection.sslSocketFactory = tls.socketFactory
            connection.hostnameVerifier = tls.hostnameVerifier
            connection.connectTimeout = SmartCastClient.TIMEOUT_MS
            connection.readTimeout = SmartCastClient.TIMEOUT_MS
            connection.requestMethod = method
            connection.setRequestProperty("Accept", "application/json")
            device.auth?.let { connection.setRequestProperty("AUTH", it) }
            if (body != null) SmartCastClient.writePayload(connection, path, body)
            val status = connection.responseCode
            val stream = if (status < 400) connection.inputStream else connection.errorStream
            val reply = SmartCastClient.readReply(status, stream)
            return DeviceReply(reply, device.pin ?: requireNotNull(tls.seenFingerprint))
        }
    }

    private fun pin(): String {
        repeat(100) {
            if (screen.exists()) return screen.readText()
            Thread.sleep(20)
        }
        throw AssertionError("There is no PIN on the screen")
    }

    private fun saved() = PairedDevice.read(store.snapshot().rows("devices").single())

    internal fun pair(): Device {
        val prompt = setup.startTv(host, "")
        val id = setup.finishTv(prompt.session, pin())
        assertEquals(id, saved().id)
        return saved().connect(lan)
    }

    private fun <T : Throwable> refusal(type: Class<T>, call: () -> Unit) = assertThrows(type) { call() }

    @Test
    fun aPhoneIsPairedWithThePinOnTheScreen() {
        val prompt = setup.startTv(host, "")
        assertEquals("M60-D1", prompt.model)
        val first = pin()
        val wrong = if (first == "1000") "1001" else "1000"
        refusal(IllegalStateException::class.java) { setup.finishTv(prompt.session, wrong) }
        val next = setup.requestNewPin(prompt.session)
        val id = setup.finishTv(next.session, pin())
        assertFalse(screen.exists())
        val device = saved()
        assertEquals(id, device.id)
        assertEquals("tv", device.kind)
        assertEquals(DevicePower.ON, device.connect(lan).power())
        // Another key, another certificate, and a phone that was never here.
        val other = Device(lan, device.endpoint.copy(auth = "0".repeat(64)))
        assertTrue(refusal(RemoteException::class.java) { other.inputs() }.needsPairing)
        val stranger = Device(lan, device.endpoint.copy(auth = null))
        assertTrue(refusal(RemoteException::class.java) { stranger.key("ok", "tv") }.needsPairing)
        val fake = Device(lan, device.endpoint.copy(pin = "0".repeat(64)))
        refusal(SSLHandshakeException::class.java) { fake.power() }
    }

    @Test
    fun everyKeyOfTheAppReachesTheTv() {
        val device = pair()
        assertEquals(QuickStartState.VERIFIED, device.enableQuickStart())
        val names = TvKey.entries.map { it.name.lowercase().replace('_', '-') }
        val digits = (0..9).map(Int::toString)
        assertEquals(33, (names + digits).size)
        for (name in names + digits - "power-off") {
            device.key(name, "tv")
            assertEquals(name, DevicePower.ON, device.power())
        }
        device.key("power-off", "tv")
        assertEquals(DevicePower.OFF, device.power())
        device.key("power-on", "tv")
        assertEquals(DevicePower.ON, device.power())
        val before = device.readVolume("tv")
        device.key("volume-up", "tv")
        device.key("volume-up", "tv")
        device.key("volume-down", "tv")
        val after = device.readVolume("tv")
        assertEquals(requireNotNull(before.level) + 1, after.level)
        assertEquals(100, after.maximum)
        device.key("mute", "tv")
        assertEquals(!after.muted, device.readVolume("tv").muted)
        device.key("mute", "tv")
        device.type("Hello, TV 1234567890", back = 3)
    }

    @Test
    fun everyPhysicalInputCanBeChosenAndNamed() {
        val device = pair()
        val menus = Menus(device, "tv")
        val inputs = device.inputs()
        val ids = (1..5).map { "hdmi$it" }
        assertEquals(ids + "lumohub", inputs.map { it.id })
        assertTrue(inputs.all { it.availableOnRemote })
        for (id in ids.drop(1) + "hdmi1") {
            assertTrue(device.selectInput(id))
            assertEquals(id, device.currentInputs(inputs).single { it.selected }.id)
            assertEquals(HdmiSignal("4K UHD", "60", "SDR"), device.hdmiSignal())
            assertEquals("Desk", menus.change("devices/$id", "name_input", "Desk"))
            assertEquals("Desk", device.inputs().single { it.id == id }.label)
            // The app opens the size of the picture with the input that is on the screen.
            val rows = menus.browse("devices")
            val present = rows.single { it.name == "current_input" }.value
            assertEquals(id, rows.single { it.label == present }.name)
            menus.change("devices/$id", "name_input", "HDMI-${id.last()}")
        }
        assertEquals("Lounge", menus.change("system", "cast_name", "Lounge"))
    }

    @Test
    fun hubIsASelectableSourceWithOrWithoutTheHomeShortcut() {
        val device = pair()
        val inputs = device.inputs()
        val hub = inputs.single { it.id == "lumohub" }
        assertEquals("Lumo Hub", hub.label)
        assertTrue(hub in inputs.homeInputs())
        assertFalse(hub.smartCast)
        fun selected() = device.currentInputs(inputs).single { it.selected }.id
        fun active() = checkNotNull(publicDevices(store.snapshot()).activeTv)
        val home = TvHome(store, TvAppAccess(store, lan))
        home.choose(active().id, "hdmi5")
        assertTrue(device.selectInput("hdmi5"))
        assertTrue(device.selectInput(hub.id))
        assertTrue(device.selectInput(hub.id))
        assertEquals(hub.id, selected())
        assertEquals("hdmi5", active().returnInput)
        assertTrue(home.go(active(), automatic = false) { true })
        assertEquals("hdmi5", selected())
        home.choose(active().id, hub.id)
        assertTrue(home.go(active(), automatic = false) { true })
        assertEquals(hub.id, selected())
        device.key("back", "tv")
        assertEquals(hub.id, selected())
        device.key("exit", "tv")
        assertEquals(hub.id, selected())
        assertTrue(device.selectInput(hub.id))
        assertTrue(device.selectInput("hdmi5"))
        assertEquals("hdmi5", selected())
        assertTrue(device.selectInput(hub.id))
        assertTrue(device.selectInput("hdmi1"))
        assertEquals("hdmi1", selected())
    }

    /** Only the test reads the simulated display. All actions go through the paired phone. */
    internal fun awaitHub(page: String, focus: String): String {
        val address = UnixDomainSocketAddress.of(File(screen.parentFile, "base/socket").path)
        repeat(150) {
            val state = SocketChannel.open(address).use { connection ->
                val request = JSONObject().put("order", "screen").toString()
                Channels.newOutputStream(connection).write((request + "\n").toByteArray())
                val line = Channels.newInputStream(connection).bufferedReader().readLine()
                JSONObject(line).getJSONObject("screen")
            }
            val hub = state.optJSONObject("hub")
            if (hub != null && hub.getBoolean("ready") && hub.getString("page") == page &&
                hub.getString("focus") == focus
            ) {
                assertEquals("lumohub", state.getJSONObject("input").getString("id"))
                assertFalse(state.getJSONObject("input").has("retained"))
                return state.getString("mark")
            }
            Thread.sleep(20)
        }
        throw AssertionError("The virtual TV did not display $page at $focus")
    }

    @Test
    fun localAppCanBeInstalledPlayedAndRemovedWithTheRemoteAlone() {
        val device = pair()
        val inputs = device.inputs()
        fun key(name: String, page: String, focus: String): String {
            device.key(name, "tv")
            return awaitHub(page, focus)
        }
        assertTrue(device.selectInput("hdmi5"))
        assertTrue(device.selectInput("lumohub"))
        awaitHub("Apps and inputs", "store")
        key("right", "Apps and inputs", "inputs")
        key("down", "Apps and inputs", "settings")
        key("up", "Apps and inputs", "inputs")
        key("left", "Apps and inputs", "store")
        key("ok", "App Store", "lanternbay")
        key("down", "App Store", "quickcount")
        key("down", "App Store", "scoreboard")
        key("ok", "Scoreboard", "install")
        key("ok", "Scoreboard", "open")
        val first = key("ok", "Scoreboard", "button0")
        assertTrue(first != key("ok", "Scoreboard", "button0"))
        key("back", "Scoreboard", "open")
        key("down", "Scoreboard", "disable")
        key("ok", "Scoreboard", "enable")
        key("ok", "Scoreboard", "open")
        key("down", "Scoreboard", "disable")
        key("down", "Scoreboard", "remove")
        key("ok", "Remove app?", "back")
        key("down", "Remove app?", "remove")
        key("ok", "App Store", "scoreboard")
        key("ok", "Scoreboard", "install")
        device.key("exit", "tv")
        awaitHub("Apps and inputs", "store")
        assertEquals("lumohub", device.currentInputs(inputs).single { it.selected }.id)
        assertTrue(device.selectInput("hdmi1"))
    }

    /** Every menu that the app shows, and every setting in it that a person can change. */
    @Test
    fun everySettingCanBeChangedAndGoesBack() {
        val menus = Menus(pair(), "tv")
        val seen = mutableListOf<String>()
        val changed = mutableListOf<String>()
        fun visit(path: String) {
            for (entry in menus.browse(path)) {
                val place = listOf(path, entry.name).filter(String::isNotEmpty).joinToString("/")
                seen.add(place)
                if (entry.kind == ControlKind.MENU) visit(requireNotNull(entry.path))
                val value = entry.value
                if (!entry.enabled || value == null) continue
                val other = when (entry.kind) {
                    ControlKind.CHOICE -> entry.choices.first { it != value }
                    ControlKind.RANGE ->
                        requireNotNull(if (value == entry.max.toString()) entry.min else entry.max)
                    else -> continue
                }
                assertEquals(place, other.toString(), menus.change(path, entry.name, other).toString())
                menus.change(path, entry.name, value)
                val now = menus.browse(path).single { it.name == entry.name }.value
                assertEquals(place, value.removeSuffix("*"), now?.removeSuffix("*"))
                changed.add(place)
            }
        }
        visit("")
        println("LUMO seen ${seen.size}: ${seen.joinToString(" ")}")
        println("LUMO changed ${changed.size}: ${changed.joinToString(" ")}")
        for (place in listOf("picture/picture_mode", "picture/contrast", "picture/more_picture/gamma",
            "timers/sleep_timer", "system/power_mode", "devices/hdmi1/hdmi_color")) {
            assertTrue(place, place in changed)
        }
    }

    @Test
    fun aPersonCanSaveAPictureMode() {
        val device = pair()
        val menus = Menus(device, "tv")
        val modes = PictureModes(device)
        val presets = modes.overview().presets
        assertEquals(6, presets.size)
        for (preset in presets.reversed()) {
            assertEquals(preset, modes.select(preset).removeSuffix("*"))
        }
        menus.change("picture", "contrast", 61)
        assertTrue(menus.action(EDIT_MODES, SAVE_MODE, valueName = "Mine"))
        assertEquals("Mine", device.value(PICTURE_MODE_PATH).toString().removeSuffix("*"))
        assertEquals("61", menus.browse("picture").single { it.name == "contrast" }.value)
        modes.select(presets.first())
        modes.select("Mine")
        modes.action("delete_picture_mode", modes.current())
        val left = device.leaf(PICTURE_MODE_PATH).getJSONArray("ELEMENTS").values()
        assertTrue(left.none { it.toString().startsWith("Mine") })
    }

    /** The app asks for the word first. The TV answers before it forgets the phone. */
    @Test
    fun aPersonCanMakeTheTvAsNew() {
        val menus = Menus(pair(), "tv")
        val entry = menus.browse(TV_ADMIN).single { it.name == TV_FACTORY_RESET }
        assertTrue(entry.enabled)
        assertEquals("RESET", entry.typed)
        refusal(IllegalArgumentException::class.java) { menus.action(TV_ADMIN, entry.name) }
        assertTrue(menus.action(TV_ADMIN, entry.name, "RESET"))
    }

    @Test
    fun aPersonCanTestTheConnection() {
        val menus = Menus(pair(), "tv")
        val folder = "network/test_connection"
        val shown = menuEntries(WifiDevice.TV, folder, folder) { menus.browse(it) }.map { it.entry }
        val test = shown.single { it.kind == ControlKind.ACTION }
        assertEquals("Test Connection", test.label)
        assertTrue(menus.action(folder, test.name))
        val results = menus.browse(folder).single { it.name == "test_connection_results" }
        val expected = "Ethernet · Connected\nGateway · Works\nDNS · Works\nInternet · Works"
        assertEquals(expected, results.value)
    }

    /** The app finds the TV again if it moves from one Wi-Fi network to another, but not if it has a cable. */
    @Test
    fun aPersonCanMoveTheTvToAnotherWifi() {
        val device = pair()
        val wifi = DeviceWifi(device, WifiDevice.TV)
        val network = "/menu_native/dynamic/tv_settings/network/"
        fun send(name: String, value: Any, request: String) =
            device.modify(network + name, device.leaf(network + name), value, request)
        fun joined(name: String) = WifiConnection("Wi-Fi", "Connected", name)
        fun await(wanted: WifiConnection) {
            repeat(100) {
                if (wifi.connection() == wanted) return
                Thread.sleep(50)
            }
            assertEquals(wanted, wifi.connection())
        }
        val wired = WifiConnection("Ethernet", "Connected", "")
        assertEquals(SetupWifiStatus(false, wired, false, false), wifi.wifiStatus())
        // A person does this in the menu on the TV, and pulls the cable.
        send("current_access_point", JSONArray().put(json("NAME" to "Café")), "MODIFY")
        await(joined("Café"))
        try {
            assertEquals(SetupWifiStatus(false, joined("Café"), false, true), wifi.wifiStatus())
            val session = setup.openSavedTvWifi(saved().id)
            val around = listOf(HomeNetwork("Café", WifiSecurity.OPEN), HomeNetwork("Home", WifiSecurity.SECURED))
            assertEquals(around, setup.scanNetworks(session))
            setup.joinNetwork(session, "Home", "a made-up phrase")
            await(joined("Home"))
            setup.verifyDevice(session, host, true)
        } finally {
            send("forget_wifi_network", "T_ACTION_V1", "ACTION")
            await(wired)
        }
    }

    @Test
    fun aPersonCanGiveTheTvAFixedAddress() {
        val device = pair()
        val place = "/menu_native/dynamic/tv_settings/network/$MANUAL_SETUP"
        fun form() = requireNotNull(IpSettings.read(device.leaf(place)))
        fun change(wanted: IpSettings) = device.changeIp(WifiDevice.TV, form(), wanted) { false }
        val lent = form()
        assertEquals(host, lent.address)
        assertTrue(lent.automatic)
        val network = host.substringBeforeLast('.')
        val fixed = lent.copy(automatic = false, address = "$network.77", primary = "9.9.9.9")
        assertTrue(change(fixed))
        assertEquals(fixed, form())
        // Another device has the last address of the network.
        val taken = fixed.copy(address = "$network.254")
        val declined = refusal(RemoteException::class.java) { change(taken) }
        assertEquals("NET_IP_MANUAL_CONFIG_ERROR", declined.result)
        assertEquals(fixed, form())
        assertTrue(change(fixed.copy(automatic = true)))
        assertEquals(lent, form())
    }

    @Test
    fun launchUsesAnInstalledHubRowAndConfirmsThePresentedFrame() {
        val device = pair()
        val target = json("NAME_SPACE" to 3, "APP_ID" to "app.scoreboard", "MESSAGE" to JSONObject.NULL)
        fun launch() = device.put("/app/launch", json("VALUE" to target))
        fun foreground() = device.get("/app/current").getJSONObject("ITEM").getJSONObject("VALUE")
        fun key(name: String, page: String, focus: String) {
            device.key(name, "tv")
            awaitHub(page, focus)
        }
        assertTrue(device.selectInput("hdmi5"))
        refusal(RemoteException::class.java) { launch() }
        val failed = device.get("/app/current").getJSONObject("ITEM").optJSONObject("VALUE")
        assertFalse(failed?.optString("APP_ID") == "app.scoreboard")
        assertTrue(device.selectInput("lumohub"))
        awaitHub("Apps and inputs", "store")
        key("ok", "App Store", "lanternbay")
        key("down", "App Store", "quickcount")
        key("down", "App Store", "scoreboard")
        key("ok", "Scoreboard", "install")
        key("ok", "Scoreboard", "open")
        key("exit", "Apps and inputs", "app.scoreboard")
        assertTrue(device.selectInput("hdmi5"))
        launch()
        awaitHub("Scoreboard", "button0")
        val inputs = device.inputs()
        fun selected() = device.currentInputs(inputs).single { it.selected }.id
        assertEquals("lumohub", selected())
        assertEquals("app.scoreboard", foreground().getString("APP_ID"))
        key("down", "Scoreboard", "button1")
        launch()
        awaitHub("Scoreboard", "button1")
        key("back", "Apps and inputs", "app.scoreboard")
        assertEquals("lumohub", selected())
        key("exit", "Apps and inputs", "app.scoreboard")
        assertEquals("lumohub", foreground().getString("APP_ID"))
        assertTrue(device.selectInput("hdmi5"))
        assertEquals("hdmi5", foreground().getString("APP_ID"))
    }

    @Test
    fun currentAppDistinguishesPresentedHubAndHdmi() {
        val device = pair()
        fun checkApp(source: String, namespace: Int) {
            assertTrue(device.selectInput(source))
            val item = device.get("/app/current").getJSONObject("ITEM")
            assertEquals("T_APP_V1", item.getString("TYPE"))
            val app = item.getJSONObject("VALUE")
            assertEquals(namespace, app.getInt("NAME_SPACE"))
            assertEquals(source, app.getString("APP_ID"))
            assertTrue(app.has("MESSAGE") && app.isNull("MESSAGE"))
        }
        checkApp("hdmi5", 8)
        checkApp("lumohub", 3)
        checkApp("hdmi1", 8)
    }

    @Test
    fun theTvTellsWhatItIsAndHowItIsConnected() {
        val device = pair()
        assertEquals(WifiConnection("Ethernet", "Connected", ""), DeviceWifi(device, WifiDevice.TV).connection())
        val phones = Menus(device, "tv").mobileDevices("contract-phone")
        assertEquals(listOf("Lumo Remote"), phones.map { it.label })
        assertEquals(R.string.mobile_current, phones.single().valueLabel)
        // What Lumo TV does not have is only not offered, which is no fault for the app.
        val path = "/menu_native/dynamic/tv_settings/$TV_TERMS_PATH"
        assertTrue(path, refusal(RemoteException::class.java) { device.get(path) }.notOffered)
    }
}
