package io.github.yuuukicreation.po0clash.ui

import io.github.yuuukicreation.po0clash.core.ShareLinkItem
import io.github.yuuukicreation.po0clash.core.ShareLinkReview
import io.github.yuuukicreation.po0clash.core.ShareLinkRisk
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ShareLinkPreviewTest {
    @Test
    fun detailLinesUseStructuredFieldsWithoutWhitespacePadding() {
        val item = item(
            name = "Node",
            scheme = "vless",
            host = "example.com",
            port = "443",
            sni = "edge.example.com",
            transport = "ws",
        )

        val lines = shareLinkDetailLines(item)

        assertEquals(listOf("VLESS", "ws", "example.com:443", "SNI edge.example.com"), lines)
        assertTrue(lines.none { it.contains("  ") || it != it.trim() })
    }

    @Test
    fun obfsAndLookAreShownOnlyWhenCarriedByTheLink() {
        val plain = item(transport = "udp", obfs = "plain", look = "")
        val disguised = item(transport = "tcp", obfs = "", look = "tls")

        assertEquals(
            listOf("VLESS", "udp", "example.com:443", "SNI edge.example.com", "OBFS plain"),
            shareLinkDetailLines(plain),
        )
        assertEquals(
            listOf("VLESS", "tcp", "example.com:443", "SNI edge.example.com", "LOOK tls"),
            shareLinkDetailLines(disguised),
        )
        assertTrue(shareLinkDetailLines(item()).none { it.startsWith("OBFS ") || it.startsWith("LOOK ") })
    }

    @Test
    fun warningCountCountsEveryRisk() {
        val review = review(
            item(risks = listOf(ShareLinkRisk.NO_TLS, ShareLinkRisk.SKIPPED_CERT_CHECK)),
            item(risks = listOf(ShareLinkRisk.NO_SNI)),
            item(),
        )

        assertEquals(3, review.warningCount)
        assertEquals(0, review().warningCount)
    }

    @Test
    fun invalidItemKeepsCoreErrorAndUnparsedRisk() {
        val invalid = item(valid = false, error = "missing host", risks = listOf(ShareLinkRisk.UNPARSED))

        assertEquals("missing host", invalid.error)
        assertEquals(listOf(ShareLinkRisk.UNPARSED), invalid.risks)
        assertEquals(listOf("UNPARSED"), invalid.risks.map { it.name })
    }

    @Test
    fun reviewCarriesCoreCounts() {
        val value = ShareLinkReview(
            items = listOf(item(), item(valid = false, error = "missing host", risks = listOf(ShareLinkRisk.UNPARSED))),
            fromBase64 = true,
            validCount = 1u,
            invalidCount = 1u,
        )

        assertEquals(1u, value.validCount)
        assertEquals(1u, value.invalidCount)
        assertTrue(value.fromBase64)
        assertEquals(1, value.warningCount)
    }

    @Test
    fun importIsEnabledOnlyWhenAtLeastOneLinkIsValid() {
        val allInvalid = review(item(valid = false, error = "missing host", risks = listOf(ShareLinkRisk.UNPARSED)))
        val oneValid = review(
            item(),
            item(valid = false, error = "missing host", risks = listOf(ShareLinkRisk.UNPARSED)),
        )

        assertEquals(0u, allInvalid.validCount)
        assertFalse(allInvalid.canImport)
        assertEquals(1u, oneValid.validCount)
        assertTrue(oneValid.canImport)
    }

    private fun review(vararg items: ShareLinkItem): ShareLinkReview = ShareLinkReview(
        items = items.toList(),
        fromBase64 = false,
        validCount = items.count { it.valid }.toUInt(),
        invalidCount = items.count { !it.valid }.toUInt(),
    )

    private fun item(
        index: UInt = 1u,
        valid: Boolean = true,
        name: String = "Node",
        scheme: String = "vless",
        host: String = "example.com",
        port: String = "443",
        sni: String = "edge.example.com",
        transport: String = "ws",
        obfs: String = "",
        look: String = "",
        tls: Boolean = true,
        risks: List<ShareLinkRisk> = emptyList(),
        warnings: List<String> = emptyList(),
        error: String = "",
    ): ShareLinkItem = ShareLinkItem(
        index = index,
        valid = valid,
        name = name,
        scheme = scheme,
        host = host,
        port = port,
        sni = sni,
        transport = transport,
        obfs = obfs,
        look = look,
        tls = tls,
        risks = risks,
        warnings = warnings,
        error = error,
    )
}
