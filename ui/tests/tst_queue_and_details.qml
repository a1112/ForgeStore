import QtQuick
import QtTest
Item {
    QtObject {
        id: storeBridge
        property var snapshot: ({ catalogue: { entries: [] }, jobs: [], installed: [], backends: ({}), jobsHasMore: true })
        property string error: ""
        function refresh() {}
    }
    TestCase {
        name: "StoreQueueAndDetails"
        property var window
        function init() {
            const input = Qt.createComponent(Qt.resolvedUrl("../qml/Main.qml"))
            compare(input.status, Component.Ready, input.errorString())
            window = input.createObject(this)
            verify(window !== null)
        }
        function cleanup() { window.destroy() }
        function test_queue_truncation_notice() {
            window.page = "queue"
            const notice = findChild(window, "queueHistoryNotice")
            verify(notice !== null)
            tryCompare(notice, "visible", true)
            compare(notice.text, "另有较早的任务未显示。")
            window.language = "en"
            tryCompare(notice, "text", "Older jobs are not shown.")
            window.state = { jobs: [], jobsHasMore: false }
            tryCompare(notice, "visible", false)
        }
        function containsText(node, value) {
            if (node.text === value) return true
            for (const child of (node.children || [])) {
                if (containsText(child, value)) return true
            }
            return false
        }
        function test_compatible_status_localized() {
            const drawer = findChild(window, "detailsDrawer")
            verify(drawer !== null)
            window.openDetails({ id: "example", name: { zhCN: "示例", en: "Example" }, delivery: { backend: "compatforge" }, compatibility: { status: "tested" } })
            tryVerify(function() { return containsText(drawer.contentItem, "已验证") }, 600, "The drawer should translate the tested status")
            window.language = "en"
            tryVerify(function() { return containsText(drawer.contentItem, "Verified") }, 600)
            window.selectedEntry = { compatibility: { status: "limited" } }
            tryVerify(function() { return containsText(drawer.contentItem, "Limited") }, 600)
        }
    }
}
