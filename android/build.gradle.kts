import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    id("com.android.library")
    id("org.jetbrains.kotlin.android")
}

// usb-serial-for-android (USB scales and adapters) is published on JitPack. The app resolves the
// plugin's dependencies with its own repositories, so JitPack is added to every project of the
// build: apps using the plugin don't have to edit their Gradle files.
rootProject.allprojects {
    repositories {
        maven { url = uri("https://jitpack.io") }
    }
}

android {
    namespace = "com.luis3132.weighing_scale"
    compileSdk = 37

    defaultConfig {
        minSdk = 21

        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
        consumerProguardFiles("consumer-rules.pro")
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_1_8
        targetCompatibility = JavaVersion.VERSION_1_8
    }
}

kotlin {
    compilerOptions {
        jvmTarget = JvmTarget.JVM_1_8
    }
}

dependencies {

    implementation("androidx.core:core-ktx:1.9.0")
    implementation("androidx.appcompat:appcompat:1.6.0")
    implementation("com.google.android.material:material:1.7.0")
    testImplementation("junit:junit:4.13.2")
    androidTestImplementation("androidx.test.ext:junit:1.1.5")
    androidTestImplementation("androidx.test.espresso:espresso-core:3.5.1")
    implementation("com.github.mik3y:usb-serial-for-android:3.12.0")
    implementation(project(":tauri-android"))
}
