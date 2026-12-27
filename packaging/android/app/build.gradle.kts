import groovy.json.JsonSlurper
import java.io.File
import java.util.Properties

plugins {
    id("com.android.application")
}

// Optional downstream branding overrides from AURORA_BRAND_CONFIG or <repo>/brand.local.json
val repoRoot: File = rootProject.projectDir.resolve("../..").canonicalFile
val brandConfigEnv: String? = System.getenv("AURORA_BRAND_CONFIG")?.takeIf { it.isNotBlank() }
val brandFile: File = if (brandConfigEnv != null) {
    val f = File(brandConfigEnv)
    if (f.isAbsolute) f else repoRoot.resolve(brandConfigEnv)
} else {
    repoRoot.resolve("brand.local.json")
}

@Suppress("UNCHECKED_CAST")
val brandMap: Map<String, Any?> = if (brandFile.isFile) {
    (JsonSlurper().parse(brandFile) as? Map<String, Any?>) ?: emptyMap()
} else {
    emptyMap()
}

val gradleAppName: String? = providers.gradleProperty("appName").orNull?.takeIf { it.isNotBlank() }
val gradlePackage: String? = providers.gradleProperty("applicationId").orNull?.takeIf { it.isNotBlank() }
val gradleVersionCode: Int? = providers.gradleProperty("versionCode").orNull?.toIntOrNull()
val gradleVersionName: String? = providers.gradleProperty("versionName").orNull?.takeIf { it.isNotBlank() }

val brandAppName: String = gradleAppName
    ?: (brandMap["app_name"] as? String)?.takeIf { it.isNotBlank() }
    ?: "OLIViewer"
val brandPackage: String = gradlePackage
    ?: (brandMap["android_package"] as? String)?.takeIf { it.isNotBlank() }
    ?: "com.oliveiralands.oliviewer"

val isFossBuild: Boolean = providers.gradleProperty("foss").orNull?.equals("true", ignoreCase = true) == true
    || gradle.startParameter.taskNames.any { it.contains("Foss", ignoreCase = true) }

val hasGoogleServices: Boolean = file("google-services.json").takeIf { it.isFile }
    ?.readText()
    ?.contains("\"$brandPackage\"") == true
val enableGoogleServices: Boolean = !isFossBuild && hasGoogleServices
if (enableGoogleServices) {
    apply(plugin = "com.google.gms.google-services")
    apply(plugin = "com.google.firebase.crashlytics")
}

@Suppress("UNCHECKED_CAST")
val brandIcons: Map<String, Any?> = (brandMap["icons"] as? Map<String, Any?>) ?: emptyMap()
val brandAndroidResDir: File? = (brandIcons["android_res_dir"] as? String)
    ?.takeIf { it.isNotBlank() }
    ?.let { raw ->
        val f = File(raw)
        if (f.isAbsolute) f else repoRoot.resolve(raw)
    }
    ?.takeIf { it.isDirectory }
    ?: repoRoot.resolve("assets/branding/android/res").takeIf { it.isDirectory }

val keyPropsFile: File = rootProject.file("key.properties")
val keyProps = Properties()
if (keyPropsFile.isFile) {
    keyPropsFile.inputStream().use { keyProps.load(it) }
}
val releaseStoreFile: String? = keyProps.getProperty("storeFile")?.takeIf { it.isNotBlank() }
    ?: System.getenv("CM_KEYSTORE_PATH")?.takeIf { it.isNotBlank() }
val releaseStorePassword: String? = keyProps.getProperty("storePassword")?.takeIf { it.isNotBlank() }
    ?: System.getenv("CM_KEYSTORE_PASSWORD")?.takeIf { it.isNotBlank() }
val releaseKeyAlias: String? = keyProps.getProperty("keyAlias")?.takeIf { it.isNotBlank() }
    ?: System.getenv("CM_KEY_ALIAS")?.takeIf { it.isNotBlank() }
val releaseKeyPassword: String? = keyProps.getProperty("keyPassword")?.takeIf { it.isNotBlank() }
    ?: System.getenv("CM_KEY_PASSWORD")?.takeIf { it.isNotBlank() }
val hasReleaseSigning: Boolean = releaseStoreFile != null
    && releaseStorePassword != null
    && releaseKeyAlias != null
    && releaseKeyPassword != null

val ciBuildNumber: Int? = System.getenv("BUILD_NUMBER")?.toIntOrNull()
    ?: System.getenv("PROJECT_BUILD_NUMBER")?.toIntOrNull()

android {
    namespace = "org.auroraviewer.aurora"
    compileSdk = 36

    defaultConfig {
        applicationId = brandPackage
        minSdk = 26
        targetSdk = 36
        versionCode = gradleVersionCode ?: ciBuildNumber ?: 1
        versionName = gradleVersionName ?: if (ciBuildNumber != null) "0.1.$ciBuildNumber" else "0.1.0"

        resValue("string", "app_name", brandAppName)
        manifestPlaceholders["appIcon"] = if (brandAndroidResDir != null) {
            "@mipmap/ic_launcher_brand"
        } else {
            "@mipmap/ic_launcher"
        }

        ndk {
            abiFilters += "arm64-v8a"
        }
    }

    flavorDimensions += "distribution"
    productFlavors {
        create("foss") {
            dimension = "distribution"
            // F-Droid / alternative stores build: fully branded for OLIViewer out of the
            // box (even without gitignored brand.local.json) and free of Google libraries.
            applicationId = brandPackage
            resValue("string", "app_name", brandAppName)
            manifestPlaceholders["appIcon"] = if (brandAndroidResDir != null) {
                "@mipmap/ic_launcher_brand"
            } else {
                "@mipmap/ic_launcher"
            }
        }
        create("play") {
            dimension = "distribution"
            applicationId = brandPackage
            resValue("string", "app_name", brandAppName)
        }
    }

    dependenciesInfo {
        // F-Droid and alternative stores reject Google Play's proprietary
        // encrypted dependency metadata block inside the APK signing block.
        includeInApk = !isFossBuild
        includeInBundle = !isFossBuild
    }

    signingConfigs {
        if (hasReleaseSigning) {
            create("release") {
                storeFile = file(releaseStoreFile!!)
                storePassword = releaseStorePassword
                keyAlias = releaseKeyAlias
                keyPassword = releaseKeyPassword
            }
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = true
            isShrinkResources = false
            proguardFiles(
                getDefaultProguardFile("proguard-android-optimize.txt"),
                "proguard-rules.pro",
            )
            ndk {
                debugSymbolLevel = "FULL"
            }
            if (hasReleaseSigning) {
                signingConfig = signingConfigs.getByName("release")
            }
            if (enableGoogleServices) {
                extensions.findByName("firebaseCrashlytics")?.let { ext ->
                    val unstrippedDir = file("build/unstripped-jniLibs").takeIf { it.isDirectory }
                        ?: file("src/main/jniLibs")
                    ext.javaClass.methods
                        .firstOrNull { it.name == "setNativeSymbolUploadEnabled" && it.parameterCount == 1 }
                        ?.invoke(ext, true)
                        ?: ext.javaClass.methods
                            .firstOrNull { it.name == "getNativeSymbolUploadEnabled" && it.parameterCount == 0 }
                            ?.invoke(ext)
                            ?.let { prop ->
                                prop.javaClass.methods
                                    .firstOrNull { it.name == "set" && it.parameterCount == 1 }
                                    ?.invoke(prop, true)
                            }
                    ext.javaClass.methods
                        .firstOrNull { it.name == "setUnstrippedNativeLibsDir" && it.parameterCount == 1 }
                        ?.invoke(ext, unstrippedDir)
                }
            }
        }
    }

    sourceSets {
        getByName("main") {
            jniLibs.srcDirs("src/main/jniLibs")
            if (brandAndroidResDir != null) {
                res.srcDir(brandAndroidResDir)
            }
        }
    }
}

dependencies {
    implementation("org.rustls:rustls-platform-verifier:0.2.0")
    implementation("org.jetbrains.kotlin:kotlin-stdlib:2.1.0")
    if (enableGoogleServices) {
        add("playImplementation", platform("com.google.firebase:firebase-bom:33.10.0"))
        add("playImplementation", "com.google.firebase:firebase-crashlytics")
        add("playImplementation", "com.google.firebase:firebase-crashlytics-ndk")
    }
}
