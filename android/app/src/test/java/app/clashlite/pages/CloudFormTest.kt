package app.clashlite.pages

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class CloudFormTest {
    private val config = CloudForm("https://dav.example.invalid/storage", "test")
    @Test fun changingServerPathOrAccountRequiresFreshCredentials() {
        assertTrue(config.sameAccount(config.copy(endpoint = config.endpoint + "/", remote = "new")))
        assertFalse(config.sameAccount(config.copy(username = "different")))
        assertFalse(config.sameAccount(config.copy(endpoint = "https://other.invalid")))
        assertFalse(config.sameAccount(config.copy(endpoint = config.endpoint + "/child")))
        assertFalse(config.toString().contains("dav.example"))
    }

    @Test fun cannotSubmitAnEmptyPasswordOrAnUnboundedHistory() {
        assertFalse(config.valid(false))
        listOf("", "0", "51", "-9").forEach { assertFalse(config.copy(keep = it).valid(true)) }
        listOf("1", "10", "50").forEach { assertTrue(config.copy(keep = it).valid(true)) }
        assertFalse(CloudForm().valid(true))
    }
}
