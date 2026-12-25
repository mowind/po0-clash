package io.github.yuuukicreation.po0clash

import android.app.Activity
import org.junit.Assert.assertEquals
import org.junit.Test

class VpnConsentTest {
    @Test
    fun grantedConsentStartsThePendingConnection() {
        assertEquals(VpnConsentOutcome.START, classifyVpnConsent(Activity.RESULT_OK, true, 0))
        assertEquals(VpnConsentOutcome.START, classifyVpnConsent(Activity.RESULT_OK, true, VPN_CONSENT_TIMEOUT_MS))
    }

    @Test
    fun deniedConsentIsReportedOnlyWhileAwaiting() {
        assertEquals(VpnConsentOutcome.REPORT_DENIED, classifyVpnConsent(Activity.RESULT_CANCELED, true, 0))
        assertEquals(VpnConsentOutcome.IGNORE, classifyVpnConsent(Activity.RESULT_CANCELED, false, 0))
    }

    @Test
    fun resultWithoutAFreshPendingRequestIsIgnored() {
        assertEquals(VpnConsentOutcome.IGNORE, classifyVpnConsent(Activity.RESULT_OK, false, 0))
        assertEquals(VpnConsentOutcome.IGNORE, classifyVpnConsent(Activity.RESULT_OK, true, VPN_CONSENT_TIMEOUT_MS + 1))
        assertEquals(VpnConsentOutcome.IGNORE, classifyVpnConsent(Activity.RESULT_OK, true, -1))
    }

    @Test
    fun unknownResultCodeIsIgnoredEvenWhileAwaiting() {
        assertEquals(VpnConsentOutcome.IGNORE, classifyVpnConsent(Activity.RESULT_FIRST_USER, true, 0))
    }
}
