package app.airhand.android.data

import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Test

class SavedDeviceTest {
    @Test
    fun autoPrivacyOverrideIsOptionalAndPersistent() {
        val old = SavedDevice.parse(JSONObject().put("code", "482913").put("hostOs", "Windows 11"))
        assertNull(old.autoPrivacy)
        for (on in listOf(true, false)) {
            val saved = old.copy(autoPrivacy = on)
            assertEquals(saved, SavedDevice.parse(saved.toJson()))
        }
        assertNull(SavedDevice.parse(old.copy(autoPrivacy = true).toJson().put("autoPrivacy", "true")).autoPrivacy)
    }

    /** 互换 Ctrl 和 ⌘：默认关闭（以前保存的设备没有这一项也是关闭），打开之后记得住 */
    @Test
    fun ctrlCommandSwapIsOffByDefaultAndRemembered() {
        val old = SavedDevice.parse(JSONObject().put("code", "482913").put("hostOs", "macOS"))
        assertFalse(old.swapCtrlCommand)
        val on = old.copy(swapCtrlCommand = true)
        assertEquals(on, SavedDevice.parse(on.toJson()))
    }
}
