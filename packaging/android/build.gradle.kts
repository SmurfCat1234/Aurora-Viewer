buildscript {
    val isFossBuild: Boolean = providers.gradleProperty("foss").orNull?.equals("true", ignoreCase = true) == true
        || gradle.startParameter.taskNames.any { it.contains("Foss", ignoreCase = true) }
    repositories {
        google()
        mavenCentral()
    }
    dependencies {
        if (!isFossBuild) {
            classpath("com.google.gms:google-services:4.4.2")
            classpath("com.google.firebase:firebase-crashlytics-gradle:3.0.3")
        }
    }
}

plugins {
    id("com.android.application") version "8.7.3" apply false
}
