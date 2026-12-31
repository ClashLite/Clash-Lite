package app.clashlite.android

import app.clashlite.android.NoticePolicy.Update
import org.junit.Assert.assertEquals
import org.junit.Test

class UpdateNoticeTest {
    @Test fun onlyUnreadBackgroundVersionsCanNotify() {
        assertEquals(Update.POST, NoticePolicy.offer(true, false, true, "0.6.3", "0.6.2"))
        assertEquals(Update.SKIP, NoticePolicy.offer(true, false, true, "0.6.3", "0.6.3"))
        assertEquals(Update.SEEN, NoticePolicy.offer(true, true, false, "0.6.3", ""))
        assertEquals(Update.SKIP, NoticePolicy.offer(false, false, true, "0.6.3", ""))
        assertEquals(Update.SKIP, NoticePolicy.offer(true, false, false, "0.6.3", ""))
        assertEquals(Update.SKIP, NoticePolicy.offer(true, false, true, "", ""))
        assertEquals(Update.SKIP, NoticePolicy.offer(true, false, true, null, ""))
    }
}
