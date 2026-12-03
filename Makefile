.PHONY: test core android apk

test: core

core:
	cd relay-core && cargo test

android:
	ANDROID_HOME=$${ANDROID_HOME:-$$HOME/Android/Sdk} ./scripts/build-android.sh

apk: android
	cd relay-android && ./gradlew :app:assembleDebug
