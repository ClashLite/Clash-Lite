package app.clashlite.pages

import app.clashlite.ui.Page
import org.junit.Assert.assertEquals
import org.junit.Test

class StartupPageTest {
    @Test fun launchOnlyEntersRealTabs() {
        assertEquals(listOf(Page.Home, Page.Nodes, Page.Profiles, Page.Rules), startupPages)
        startupPages.forEach { assertEquals(it, startupPage(it.name)) }
    }

    @Test fun invalidOrOldPageOpensHome() {
        listOf(null, "", "invalid", Page.More.name).forEach { assertEquals(Page.Home, startupPage(it)) }
    }
}
