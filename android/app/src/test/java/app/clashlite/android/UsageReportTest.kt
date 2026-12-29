package app.clashlite.android

import org.junit.Assert.*
import org.junit.Test

class UsageReportTest {
    private val days = List(29) { UsageDay(19782L - it, if (it == 0) Usage(40, 2) else Usage.Zero) }

    @Test fun rollingRangeIncludesTodayAndDoesNotReplaceCalendarTotals() {
        val report = requireNotNull(UsageReport.merge(19783, Usage(7, 9), Usage(7, 9), days, null))
        assertEquals(7, report.window(true).size)
        assertEquals(30, report.window(false).size)
        assertEquals(19754L, report.window(false).last().day)
        assertEquals(Usage(7, 9), report.month)
        assertEquals(Usage(47, 11), report.window(false).fold(Usage.Zero) { acc, day -> acc + day.amount })
    }

    @Test fun onlyOneDayOfSamplesMayShareTheSameHistory() {
        val report = requireNotNull(UsageReport.merge(19783, Usage.Zero, Usage.Zero, days, null))
        val next = requireNotNull(UsageReport.merge(19783, Usage(9, 5), Usage(9, 5), null, report))
        assertSame(report.previous, next.previous)
        assertEquals(Usage(9, 5), next.today.amount)
        for (day in listOf(19782L, 19784L)) {
            assertNull(UsageReport.merge(day, Usage.Zero, Usage.Zero, null, report))
            assertNull(UsageReport.merge(day, Usage.Zero, Usage.Zero, days, report))
        }
        assertNull(UsageReport.merge(19783, Usage.Zero, Usage.Zero, days.dropLast(1), null))
        assertNull(UsageReport.merge(19783, Usage.Zero, Usage.Zero, days.reversed(), null))
        assertNull(UsageReport.merge(19783, Usage.Zero, Usage.Zero, null, null))
    }

    @Test fun totalsAndChartScaleNeverWrapNegative() {
        val huge = Usage(Long.MAX_VALUE, Long.MAX_VALUE)
        assertEquals(Long.MAX_VALUE, huge.total)
        assertEquals(huge, huge + Usage(1, 2))
        assertEquals(0L, Usage.Zero.total)
    }
}
