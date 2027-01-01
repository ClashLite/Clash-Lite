pluginManagement { repositories { google(); mavenCentral(); gradlePluginPortal() } }
dependencyResolutionManagement {
    repositoriesMode.set(RepositoriesMode.FAIL_ON_PROJECT_REPOS)
    repositories { google(); mavenCentral() }
}
rootProject.name = "ClashLite"
include(":app")

// 与 Android CI 使用同一份锁定源码。在独立副本中构建，避免写入组件库的工作目录。
includeBuild("../.local/liquid-glass-compose")
